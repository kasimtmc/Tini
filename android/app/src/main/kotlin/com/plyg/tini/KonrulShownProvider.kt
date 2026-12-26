package com.plyg.tini

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri

/**
 * What Tını shows now, for Konrul's fling (docs/konrul-contract.md §3): `/shown` has one row, the playing local track
 * (a MediaStore uri Konrul can read), or none. Tını serves no file of its own. Guarded by
 * com.plyg.permission.AIRLINK_API: only Konrul reads it.
 */
class KonrulShownProvider : ContentProvider() {
    override fun onCreate() = true

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?, args: Array<out String>?, sort: String?): Cursor? {
        if (uri.pathSegments.firstOrNull() != "shown") return null
        val cursor = MatrixCursor(arrayOf("uri", "mime", "name"))
        val parts = TiniBridge.shown.split('\t')
        if (parts.size == 3 && parts[0].isNotEmpty()) cursor.addRow(arrayOf(parts[0], parts[1], parts[2]))
        return cursor
    }

    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, args: Array<out String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?) = 0
}
