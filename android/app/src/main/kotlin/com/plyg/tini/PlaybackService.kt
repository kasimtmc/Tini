package com.plyg.tini

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Handler
import android.os.Looper
import dev.kompozr.KompozService

/**
 * The foreground service (type `mediaPlayback`) that keeps Tını's process while it plays for another device's Tını
 * with no screen (Konrul started it, or the screen is locked): its notification shows Tını's name and opens it. Its
 * Rust side is the one `tini::headless` registers (KompozR's KompozService).
 *
 * Started two ways:
 * - by Konrul (exported, AIRLINK_API only; found by its APP_MESSAGE intent filter) with a message from another
 *   device's Tını, `startForegroundService` from Konrul's process, which Android allows where it wouldn't allow Tını
 *   in the background: in the foreground first, then the message handed to Rust as [AppMessageReceiver] does;
 * - by Rust as a controller comes ([TiniBridge.serve]).
 * Stopped by Rust as the last controller leaves (never before it is in the foreground: a stop asked earlier is done
 * right after), and by itself a while after a start that no controller followed (a play refused, never approved).
 */
class PlaybackService : KompozService() {
    private val handler = Handler(Looper.getMainLooper())
    private val idle = Runnable { if (!TiniBridge.serving) stopSelf() }

    override fun onCreate() {
        super.onCreate()
        running = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // (Android wants it in the foreground within seconds of the start, before anything else)
        try {
            startForeground(NOTIFICATION_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            foreground = true
        } catch (e: Exception) {
            android.util.Log.i("tini", "remote: the playback service isn't in the foreground (${e.javaClass.simpleName})")
        }
        val result = super.onStartCommand(intent, flags, startId)
        handler.removeCallbacks(idle)
        handler.postDelayed(idle, IDLE_MS)
        if (intent != null && AppMessageReceiver.deliver(this, intent)) {
            // (Konrul's message: Rust decides; a stop asked before it doesn't count)
            stopAsked = false
        } else if (stopAsked && !TiniBridge.serving) {
            stopSelf()
        }
        return result
    }

    override fun onDestroy() {
        handler.removeCallbacks(idle)
        if (running === this) running = null
        foreground = false
        super.onDestroy()
    }

    private fun notification(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager?.createNotificationChannel(
            NotificationChannel(CHANNEL, getString(R.string.app_name), NotificationManager.IMPORTANCE_LOW)
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle(getString(R.string.app_name))
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setContentIntent(open)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val CHANNEL = "playback"
        private const val NOTIFICATION_ID = 1
        /** A start no controller followed: let go after the approval's wait (60 s) and a little more. */
        private const val IDLE_MS = 70_000L

        /** The service made now (main thread). */
        private var running: PlaybackService? = null
        /** It ran startForeground (main thread). */
        private var foreground = false
        /** A stop was asked before it was in the foreground: done right after (main thread). */
        private var stopAsked = false

        /**
         * Rust no longer plays for a controller: the service stopped once it is in the foreground (never before: Android
         * would end the app for a foreground start without its startForeground). On the main thread.
         */
        fun stop() {
            val service = running
            if (service != null && foreground) {
                stopAsked = false
                service.stopSelf()
            } else {
                stopAsked = true
            }
        }

        /** Its own let-go after a start called off: Rust stops it when it is done (main thread). */
        fun keep() {
            val service = running ?: return
            service.handler.removeCallbacks(service.idle)
        }

        /** A start asked again (Rust plays for a controller): an earlier stop no longer counts. On the main thread. */
        fun started() {
            stopAsked = false
        }
    }
}
