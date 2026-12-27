package com.plyg.tini

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.kompozr.KompozRuntime

/**
 * Konrul's message from another device's Tını while Tını isn't running (Konrul's relay, `open`), when Konrul couldn't
 * start [PlaybackService] with it (Android refused it the background start) or is a Konrul that only broadcasts: an
 * explicit broadcast that only Konrul may send (AIRLINK_API) and that starts the process and carries the message
 * itself. Rust gets it as one read from Konrul's events, and starts the foreground service itself once it plays for
 * the sender (which Android may refuse in the background on 12 and later). Nothing of the message is logged.
 */
class AppMessageReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        deliver(context, intent)
    }

    companion object {
        const val ACTION_APP_MESSAGE = "com.plyg.airlink.action.APP_MESSAGE"
        private const val EXTRA_DEVICE = "com.plyg.airlink.extra.DEVICE"
        private const val EXTRA_APP = "com.plyg.airlink.extra.APP"
        private const val EXTRA_BODY = "com.plyg.airlink.extra.BODY"

        /**
         * Konrul's APP_MESSAGE `intent` (its broadcast, or its start of [PlaybackService]) handed to Rust: KompozR's
         * runtime and the bridge started first, with no screen if there is none. False (nothing done) for another
         * action or a missing extra. On the main thread.
         */
        fun deliver(context: Context, intent: Intent): Boolean {
            if (intent.action != ACTION_APP_MESSAGE) return false
            val device = intent.getStringExtra(EXTRA_DEVICE)?.takeIf { it.isNotEmpty() } ?: return false
            val sender = intent.getStringExtra(EXTRA_APP)?.takeIf { it.isNotEmpty() } ?: return false
            val body = intent.getStringExtra(EXTRA_BODY)?.takeIf { it.isNotEmpty() } ?: return false
            KompozRuntime.ensureStarted(context)
            TiniBridge.start(context)
            TiniBridge.message(device, sender, body)
            return true
        }
    }
}
