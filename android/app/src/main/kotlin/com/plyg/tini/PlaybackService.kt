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
 * Rust side is the one `tini::headless` registers (KompozR's KompozService). Started by Konrul's message
 * ([AppMessageReceiver]) and by Rust as a controller comes ([TiniBridge.serve]); stopped by Rust as the last one
 * leaves, and by itself a while after a start that no controller followed (a play refused, or never approved).
 */
class PlaybackService : KompozService() {
    private val handler = Handler(Looper.getMainLooper())
    private val idle = Runnable { if (!TiniBridge.serving) stopSelf() }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // (Android wants it in the foreground within seconds of the start)
        startForeground(NOTIFICATION_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        handler.removeCallbacks(idle)
        handler.postDelayed(idle, IDLE_MS)
        return super.onStartCommand(intent, flags, startId)
    }

    override fun onDestroy() {
        handler.removeCallbacks(idle)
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

    private companion object {
        const val CHANNEL = "playback"
        const val NOTIFICATION_ID = 1
        /** A start no controller followed: let go after the approval's wait (60 s) and a little more. */
        const val IDLE_MS = 70_000L
    }
}
