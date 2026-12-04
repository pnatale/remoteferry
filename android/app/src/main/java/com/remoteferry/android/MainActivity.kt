package com.remoteferry.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import com.remoteferry.android.ui.GesturesScreen
import com.remoteferry.android.ui.HomeScreen
import com.remoteferry.android.ui.PasswordSheet
import com.remoteferry.android.ui.RemoteFerryTheme
import com.remoteferry.android.ui.SessionScreen
import com.remoteferry.android.ui.SettingsScreen

class MainActivity : ComponentActivity() {
    private val model get() = (application as RemoteFerryApp).model

    override fun onCreate(savedInstanceState: Bundle?) {
        // Light status bar icons: the home header is dark in both themes.
        enableEdgeToEdge(statusBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT))
        super.onCreate(savedInstanceState)
        val model = model
        setContent {
            RemoteFerryTheme {
                var settings by rememberSaveable { mutableStateOf(false) }
                val session = model.session
                when {
                    session != null -> SessionScreen(model, session)
                    model.showGestures -> GesturesScreen(model)
                    settings -> {
                        BackHandler { settings = false }
                        SettingsScreen(model) { settings = false }
                    }
                    else -> HomeScreen(model, onSettings = { settings = true })
                }
                if (model.passwordRequest != null) PasswordSheet(model)
                model.alert?.let { text ->
                    AlertDialog(
                        onDismissRequest = { model.alert = null },
                        text = { Text(text) },
                        confirmButton = { TextButton(onClick = { model.alert = null }) { Text(stringResource(R.string.ok)) } },
                    )
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        model.onForeground()
    }

    override fun onStop() {
        super.onStop()
        model.onBackground()
    }
}
