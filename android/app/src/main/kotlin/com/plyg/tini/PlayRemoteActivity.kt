package com.plyg.tini

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import dev.kompozr.KompozRuntime

/**
 * Another plyGround app's word (Raf's) to play songs that live on another Konrul device: the device's Konrul id
 * ([EXTRA_DEVICE]), its own paths in queue order ([EXTRA_PATHS]) and the one to start with ([EXTRA_INDEX], else the
 * first). Tını streams them (Konrul's files.stream) in place of its queue, then comes to the front; this activity
 * shows nothing and ends. Only apps holding AIRLINK_API may start it. Nothing of the intent is logged.
 */
class PlayRemoteActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val device = intent.getStringExtra(EXTRA_DEVICE)?.takeIf { it.isNotEmpty() }
        val paths = intent.getStringArrayExtra(EXTRA_PATHS)?.filter { it.isNotEmpty() && '\u0000' !in it }
        if (intent.action == ACTION_PLAY_REMOTE && device != null && !paths.isNullOrEmpty()) {
            KompozRuntime.ensureStarted(this)
            TiniBridge.start(this)
            TiniBridge.playRemote(device, paths, intent.getIntExtra(EXTRA_INDEX, 0))
            startActivity(
                Intent(this, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT),
            )
        }
        finish()
    }

    companion object {
        const val ACTION_PLAY_REMOTE = "com.plyg.tini.action.PLAY_REMOTE"
        const val EXTRA_DEVICE = "com.plyg.konrul.DEVICE"
        const val EXTRA_PATHS = "com.plyg.konrul.PATHS"
        const val EXTRA_INDEX = "com.plyg.konrul.INDEX"
    }
}
