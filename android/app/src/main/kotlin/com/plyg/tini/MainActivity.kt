package com.plyg.tini

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Bundle
import dev.kompozr.KompozActivity

/** Tını's activity: drawn by KompozR (libtini.so); TiniBridge is what the Rust side calls for Android's music. */
class MainActivity : KompozActivity() {
    /**
     * Konrul's fling (its ordered FLUNG broadcast, guarded by AIRLINK_API), answered only while Tını is on screen: the
     * playing local track's uri (the one `/shown` gives), or none. Registered in onResume, gone in onPause.
     */
    private val flung = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val uri = TiniBridge.shown.split('\t').firstOrNull()?.takeIf { it.isNotEmpty() }
            resultCode = Activity.RESULT_OK
            setResultExtras(Bundle().apply { putStringArrayList(EXTRA_URIS, ArrayList(listOfNotNull(uri))) })
        }
    }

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
        val filter = IntentFilter(ACTION_FLUNG)
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(flung, filter, AIRLINK_API, null, Context.RECEIVER_EXPORTED)
        else registerReceiver(flung, filter, AIRLINK_API, null)
        // A permission changed in the system's settings while away: the library is read again.
        TiniBridge.resumed()
    }

    override fun onPause() {
        unregisterReceiver(flung)
        TiniBridge.paused()
        super.onPause()
    }

    override fun onDestroy() {
        TiniBridge.destroyed(isFinishing)
        super.onDestroy()
    }

    private companion object {
        const val ACTION_FLUNG = "com.plyg.airlink.action.FLUNG"
        const val EXTRA_URIS = "com.plyg.airlink.extra.URIS"
        const val AIRLINK_API = "com.plyg.permission.AIRLINK_API"
    }
}
