package com.plyg.tini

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

    override fun onResume() {
        super.onResume()
        // A permission changed in the system's settings while away: the library is read again.
        TiniBridge.resumed()
    }
}
