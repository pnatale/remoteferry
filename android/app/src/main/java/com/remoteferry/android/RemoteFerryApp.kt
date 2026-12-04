package com.remoteferry.android

import android.app.Application
import com.remoteferry.android.model.AppModel

class RemoteFerryApp : Application() {
    /** Created on first use, from the main thread. */
    val model: AppModel by lazy { AppModel(this) }
}
