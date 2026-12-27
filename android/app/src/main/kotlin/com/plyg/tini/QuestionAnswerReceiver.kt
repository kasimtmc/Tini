package com.plyg.tini

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * The Allow and Refuse buttons of the notification that asks whether another device may control Tını
 * (TiniBridge.ask): the answer, with the question's id and device the notification carried, handed to TiniBridge,
 * which tells Rust. Not exported: only Tını's own notification sends to it.
 */
class QuestionAnswerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getLongExtra(TiniBridge.EXTRA_QUESTION, -1)
        val device = intent.getByteArrayExtra(TiniBridge.EXTRA_DEVICE)
        if (id < 0 || device == null || device.isEmpty()) return
        TiniBridge.answered(context, id, device, intent.getBooleanExtra(TiniBridge.EXTRA_ALLOW, false))
    }
}
