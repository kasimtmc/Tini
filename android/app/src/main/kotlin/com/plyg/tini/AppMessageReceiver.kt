package com.plyg.tini

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.kompozr.KompozRuntime

/**
 * Konrul's message from another device's Tını while Tını isn't running (Konrul's relay, `open`): an explicit broadcast
 * that only Konrul may send (AIRLINK_API, which it declares) and that starts the process and carries the message
 * itself. KompozR's runtime and the bridge are started without a screen, the foreground service is started while
 * Android may let it be (it stops by itself unless Rust plays for the sender), and the message goes to Rust, which
 * handles it as one read from Konrul's events. Nothing of the message is logged.
 */
class AppMessageReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_APP_MESSAGE) return
        val device = intent.getStringExtra(EXTRA_DEVICE)?.takeIf { it.isNotEmpty() } ?: return
        val sender = intent.getStringExtra(EXTRA_APP)?.takeIf { it.isNotEmpty() } ?: return
        val body = intent.getStringExtra(EXTRA_BODY)?.takeIf { it.isNotEmpty() } ?: return
        KompozRuntime.ensureStarted(context)
        TiniBridge.start(context)
        TiniBridge.startPlayback(context)
        TiniBridge.message(device, sender, body)
    }

    private companion object {
        const val ACTION_APP_MESSAGE = "com.plyg.airlink.action.APP_MESSAGE"
        const val EXTRA_DEVICE = "com.plyg.airlink.extra.DEVICE"
        const val EXTRA_APP = "com.plyg.airlink.extra.APP"
        const val EXTRA_BODY = "com.plyg.airlink.extra.BODY"
    }
}
