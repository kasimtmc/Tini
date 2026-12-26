package com.plyg.tini

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri

/**
 * What Tını shows now, for Konrul's fling (docs/konrul-contract.md §3): `/shown` has one row, the playing local track
 * (a MediaStore uri Konrul can read), or none. Asked with `?foreground=1` (Konrul without its accessibility service,
 * asking each plyGround app in turn), it answers only while Tını is on screen (null otherwise), with a `foreground`
 * column set to 1. Tını serves no file of its own. Guarded by
 * com.plyg.permission.AIRLINK_API: only Konrul reads it.
 */
class KonrulShownProvider : ContentProvider() {
    override fun onCreate() = true

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?, args: Array<out String>?, sort: String?): Cursor? {
        if (uri.pathSegments.firstOrNull() != "shown") return null
        // (Konrul without its accessibility service asks each plyGround app: only the one on screen answers)
        val foreground = uri.getQueryParameter("foreground") == "1"
        if (foreground && !onScreen) return null
        val columns = if (foreground) arrayOf("uri", "mime", "name", "foreground") else arrayOf("uri", "mime", "name")
        val cursor = MatrixCursor(columns)
        val parts = TiniBridge.shown.split('\t')
        if (parts.size == 3 && parts[0].isNotEmpty()) {
            cursor.addRow(if (foreground) arrayOf<Any>(parts[0], parts[1], parts[2], 1) else arrayOf<Any>(parts[0], parts[1], parts[2]))
        }
        return cursor
    }

    companion object {
        /** Whether Tını's activity is resumed (on screen, in picture-in-picture or a split window too). */
        @Volatile @JvmStatic var onScreen = false
    }

    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, args: Array<out String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?) = 0
}
