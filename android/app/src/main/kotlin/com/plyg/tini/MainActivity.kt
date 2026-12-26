package com.plyg.tini

import android.content.Intent
import android.os.Bundle
import dev.kompozr.KompozActivity

/** Tını's activity: drawn by KompozR (libtini.so); TiniBridge is what the Rust side calls for Android's music. */
class MainActivity : KompozActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        TiniBridge.init(this)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        TiniBridge.permissionsResult()
    }

    @Deprecated("Activity's own result path (KompozActivity is a plain Activity)")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION") super.onActivityResult(requestCode, resultCode, data)
        TiniBridge.activityResult(requestCode, resultCode, data)
    }

    override fun onResume() {
        super.onResume()
        KonrulShownProvider.onScreen = true
        // A permission changed in the system's settings while away: the library is read again.
        TiniBridge.resumed()
    }

    override fun onPause() {
        KonrulShownProvider.onScreen = false
        super.onPause()
    }
}
