package com.plyg.tini

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * The Allow and Refuse buttons of the notification that asks whether another device may control Tını
 * (TiniBridge.ask): the answer handed to TiniBridge, which tells Rust. Not exported: only Tını's own notification
 * sends to it.
 */
class QuestionAnswerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getLongExtra(TiniBridge.EXTRA_QUESTION, -1)
        if (id < 0) return
        TiniBridge.answered(context, id, intent.getBooleanExtra(TiniBridge.EXTRA_ALLOW, false))
    }
}
