package com.remoteferry.android.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.ArrowForward
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Forum
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.KeyboardCommandKey
import androidx.compose.material.icons.outlined.Monitor
import androidx.compose.material.icons.outlined.MonitorHeart
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.remoteferry.android.R
import com.remoteferry.android.model.AppModel
import com.remoteferry.android.model.RemoteSession

/** Full-screen remote session: the remote screen plus a minimal toolbar that collapses to a small tab. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SessionScreen(model: AppModel, session: RemoteSession) {
    var collapsed by remember { mutableStateOf(false) }
    var specialKeys by remember { mutableStateOf(false) }
    var confirmClose by remember { mutableStateOf(false) }
    var screen by remember { mutableStateOf<RemoteScreenView?>(null) }
    val keyboard = WindowInsets.isImeVisible

    ImmersiveMode()
    BackHandler { confirmClose = true }

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        AndroidView(
            factory = { ctx -> RemoteScreenView(ctx, session, model.prefs).also { screen = it; it.keepScreenOn = true } },
            update = { v ->
                // Read the state the view draws, so Compose calls this again when it changes.
                session.videoWidth; session.videoHeight; session.fill; session.showPointer
                session.pointerX; session.pointerY; session.receiving
                v.refresh()
            },
            modifier = Modifier.fillMaxSize().imePadding(),
        )

        if (!session.receiving) {
            Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
                CircularProgressIndicator(color = Color.White)
                Text(
                    stringResource(R.string.connecting_to, session.name),
                    color = Brand.barText, fontSize = 15.sp, fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(top = 14.dp),
                )
            }
        }

        Column(
            Modifier
                .align(Alignment.TopCenter)
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .padding(top = 6.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (collapsed) CollapsedTab(session) { collapsed = false }
            else Toolbar(
                session = session,
                keyboard = keyboard,
                specialKeys = specialKeys,
                onCollapse = { collapsed = true },
                onKeyboard = { screen?.setKeyboard(!keyboard) },
                onSpecialKeys = { specialKeys = !specialKeys },
                onResetZoom = { screen?.resetZoom() },
                onClose = { confirmClose = true },
            )
            session.warning?.let { w ->
                Text(
                    w, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Color(0xFF14213D),
                    modifier = Modifier
                        .padding(horizontal = 16.dp)
                        .background(Color(0xFFFFE2B8), RoundedCornerShape(10.dp))
                        .clickable { session.warning = null }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                )
            }
            AnimatedVisibility(session.toast != null, enter = fadeIn(), exit = fadeOut()) {
                Text(
                    session.toast ?: "", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Brand.barText, maxLines = 2,
                    modifier = Modifier
                        .padding(horizontal = 16.dp)
                        .background(Brand.bar, RoundedCornerShape(10.dp))
                        .clickable {
                            if (session.unread > 0) session.updateChatOpen(true)
                            session.toast = null
                        }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                )
            }
        }

        if (specialKeys || keyboard) {
            Box(Modifier.align(Alignment.BottomCenter).imePadding()) {
                SpecialKeysBar(session, Modifier.then(if (keyboard) Modifier else Modifier.navigationBarsPadding()))
            }
        }
    }

    if (session.chatOpen) ChatSheet(session) { session.updateChatOpen(false) }

    if (confirmClose) {
        AlertDialog(
            onDismissRequest = { confirmClose = false },
            title = { Text(stringResource(R.string.close_session_q, session.name)) },
            confirmButton = {
                TextButton(onClick = { confirmClose = false; model.endSession() }) {
                    Text(stringResource(R.string.close_session), color = Color(0xFFB3261E))
                }
            },
            dismissButton = { TextButton(onClick = { confirmClose = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

/** Hide the status and navigation bars while the session is open (a swipe shows them for a moment). */
@Composable
private fun ImmersiveMode() {
    val view = LocalView.current
    val activity = LocalContext.current as? Activity ?: return
    DisposableEffect(Unit) {
        val c = WindowCompat.getInsetsController(activity.window, view)
        c.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        c.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { c.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

@Composable
private fun CollapsedTab(session: RemoteSession, onExpand: () -> Unit) {
    val label = stringResource(R.string.show_toolbar)
    Row(
        Modifier
            .background(Brand.bar, RoundedCornerShape(14.dp))
            .clickable(onClickLabel = label, role = Role.Button) { onExpand() }
            .defaultMinSize(minHeight = 44.dp)
            .padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(7.dp).background(if (session.statsOk) Brand.online else Brand.warn, CircleShape))
        Text(session.name, color = Brand.barText, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, modifier = Modifier.padding(horizontal = 8.dp))
        Icon(Icons.Outlined.KeyboardArrowDown, contentDescription = label, tint = Brand.barText, modifier = Modifier.size(18.dp))
    }
}

@Composable
private fun Toolbar(
    session: RemoteSession,
    keyboard: Boolean,
    specialKeys: Boolean,
    onCollapse: () -> Unit,
    onKeyboard: () -> Unit,
    onSpecialKeys: () -> Unit,
    onResetZoom: () -> Unit,
    onClose: () -> Unit,
) {
    BoxWithConstraints(Modifier.padding(horizontal = 8.dp)) {
        val full = maxWidth >= 640.dp
        // The close button stays visible; the rest scrolls when the screen is narrow.
        Row(
            Modifier
                .background(Brand.bar, RoundedCornerShape(16.dp))
                .padding(6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
        Row(
            Modifier.weight(1f, fill = false).horizontalScroll(rememberScrollState()),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            BarButton(Icons.Outlined.KeyboardArrowUp, stringResource(R.string.collapse_toolbar), onClick = onCollapse)
            BarButton(Icons.Outlined.Keyboard, stringResource(R.string.keyboard), active = keyboard, onClick = onKeyboard)
            BarButton(Icons.Outlined.KeyboardCommandKey, stringResource(R.string.special_keys), active = specialKeys, onClick = onSpecialKeys)

            if (session.monitors.size > 1) {
                var open by remember { mutableStateOf(false) }
                Box {
                    BarButton(
                        Icons.Outlined.Monitor,
                        stringResource(R.string.monitor_of, session.activeMonitor + 1, session.monitors.size),
                        badge = "${session.activeMonitor + 1}",
                    ) { open = true }
                    DropdownMenu(open, onDismissRequest = { open = false }) {
                        session.monitors.forEachIndexed { i, name ->
                            DropdownMenuItem(
                                text = { Text(name) },
                                leadingIcon = { if (i == session.activeMonitor) Icon(Icons.Outlined.Check, null) else Spacer(Modifier.size(24.dp)) },
                                onClick = { open = false; session.selectMonitor(i) },
                            )
                        }
                    }
                }
            }

            ViewMenu(session, onResetZoom)

            if (session.chatAvailable) {
                val unread = session.unread
                BarButton(
                    Icons.Outlined.Forum,
                    if (unread > 0) stringResource(R.string.chat_unread, unread) else stringResource(R.string.chat),
                    badge = if (unread > 0) "${minOf(unread, 9)}" else null,
                ) { session.updateChatOpen(true) }
            }

            Box(Modifier.padding(horizontal = 4.dp).width(1.dp).height(28.dp).background(Color.White.copy(alpha = 0.18f)))

            QualityMenu(session, full)

            if (full && session.stats.isNotEmpty()) {
                Row(
                    Modifier.padding(horizontal = 8.dp).semantics(mergeDescendants = true) {},
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(7.dp).background(if (session.statsOk) Brand.online else Brand.warn, CircleShape))
                    Text(session.stats, style = Theme.mono(12.sp), color = Brand.barMuted, maxLines = 1, modifier = Modifier.padding(start = 6.dp))
                }
            }

        }
            val closeLabel = stringResource(R.string.close_session)
            Box(
                Modifier
                    .size(44.dp)
                    .background(Brand.brand, RoundedCornerShape(11.dp))
                    .clickable(onClickLabel = closeLabel, role = Role.Button) { onClose() }
                    .semantics { contentDescription = closeLabel },
                contentAlignment = Alignment.Center,
            ) { Icon(Icons.Outlined.Close, contentDescription = null, tint = Color.White) }
        }
    }
}

@Composable
private fun ViewMenu(session: RemoteSession, onResetZoom: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        BarButton(Icons.Outlined.Tune, stringResource(R.string.view_menu)) { open = true }
        DropdownMenu(open, onDismissRequest = { open = false }) {
            ToggleItem(stringResource(R.string.show_pointer), session.showPointer) { session.updateShowPointer(it) }
            ToggleItem(stringResource(R.string.fill_screen), session.fill) { session.updateFill(it) }
            DropdownMenuItem(text = { Text(stringResource(R.string.reset_zoom)) }, onClick = { open = false; onResetZoom() })
            DropdownMenuItem(text = { Text(stringResource(R.string.refresh_image)) }, onClick = { open = false; session.refresh() })
            if (session.clipAvailable) {
                HorizontalDivider()
                Text(stringResource(R.string.clipboard), fontSize = 12.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp))
                ToggleItem(stringResource(R.string.shared_clipboard), session.clipSync) { session.updateClipSync(it) }
                DropdownMenuItem(text = { Text(stringResource(R.string.send_clipboard)) }, onClick = { open = false; session.sendClipboard() })
            }
        }
    }
}

@Composable
private fun ToggleItem(text: String, on: Boolean, onChange: (Boolean) -> Unit) {
    DropdownMenuItem(
        text = { Text(text) },
        trailingIcon = {
            Switch(checked = on, onCheckedChange = null, colors = SwitchDefaults.colors(checkedTrackColor = Brand.brand), modifier = Modifier.padding(start = 12.dp))
        },
        onClick = { onChange(!on) },
    )
}

@Composable
private fun QualityMenu(session: RemoteSession, full: Boolean) {
    var open by remember { mutableStateOf(false) }
    val names = mapOf(
        "auto" to stringResource(R.string.quality_auto),
        "speed" to stringResource(R.string.quality_speed),
        "smooth" to stringResource(R.string.quality_smooth),
    )
    val current = names[session.quality] ?: names.getValue("auto")
    val label = stringResource(R.string.quality_is, current)
    Box {
        Row(
            Modifier
                .defaultMinSize(minHeight = 44.dp)
                .background(Color.White.copy(alpha = 0.14f), RoundedCornerShape(11.dp))
                .clickable(onClickLabel = label, role = Role.Button) { open = true }
                .semantics { contentDescription = label }
                .padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Outlined.MonitorHeart, contentDescription = null, tint = Color.White, modifier = Modifier.size(20.dp))
            if (full) Text(current, color = Color.White, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, modifier = Modifier.padding(start = 6.dp))
            Icon(Icons.Outlined.KeyboardArrowDown, contentDescription = null, tint = Color.White, modifier = Modifier.padding(start = 4.dp).size(16.dp))
        }
        DropdownMenu(open, onDismissRequest = { open = false }) {
            names.forEach { (k, name) ->
                DropdownMenuItem(
                    text = { Text(name) },
                    leadingIcon = { if (k == session.quality) Icon(Icons.Outlined.Check, null) else Spacer(Modifier.size(24.dp)) },
                    onClick = { open = false; session.updateQuality(k) },
                )
            }
        }
    }
}

@Composable
private fun BarButton(icon: ImageVector, label: String, active: Boolean = false, badge: String? = null, onClick: () -> Unit) {
    Box(
        Modifier
            .size(44.dp)
            .background(if (active) Color.White.copy(alpha = 0.14f) else Color.Transparent, RoundedCornerShape(11.dp))
            .clickable(onClickLabel = label, role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = label
                selected = active
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = Brand.barText)
        if (badge != null) {
            Text(
                badge, fontSize = 10.sp, fontWeight = FontWeight.Bold, color = Color(0xFF14213D), textAlign = TextAlign.Center,
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .offset((-3).dp, (-4).dp)
                    .defaultMinSize(minWidth = 15.dp, minHeight = 15.dp)
                    .background(Brand.accent, CircleShape)
                    .padding(horizontal = 3.dp),
            )
        }
    }
}

/** Ctrl, Alt, Cmd (latching), Esc, Tab, arrows, Ctrl+Alt+Del and F1–F12. */
@Composable
fun SpecialKeysBar(session: RemoteSession, modifier: Modifier = Modifier) {
    Column(
        modifier
            .fillMaxWidth()
            .background(Brand.keysBackground)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Latch(session, "Ctrl", "ControlLeft")
            Latch(session, "Alt", "AltLeft")
            Latch(session, if (session.hostOs == "windows") "Win" else "Cmd", "MetaLeft")
            KeyButton("Esc") { session.tap("Escape") }
            KeyButton("Tab") { session.tap("Tab") }
            ArrowKey(Icons.AutoMirrored.Outlined.ArrowBack, stringResource(R.string.arrow_left)) { session.tap("ArrowLeft") }
            ArrowKey(Icons.Outlined.ArrowUpward, stringResource(R.string.arrow_up)) { session.tap("ArrowUp") }
            ArrowKey(Icons.Outlined.ArrowDownward, stringResource(R.string.arrow_down)) { session.tap("ArrowDown") }
            ArrowKey(Icons.AutoMirrored.Outlined.ArrowForward, stringResource(R.string.arrow_right)) { session.tap("ArrowRight") }
            Box(
                Modifier
                    .defaultMinSize(minHeight = 44.dp)
                    .border(1.dp, Brand.accent, RoundedCornerShape(10.dp))
                    .clickable(role = Role.Button) { session.ctrlAltDel() }
                    .padding(horizontal = 12.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    if (session.hostOs == "macos") "Cmd+Opt+Esc" else stringResource(R.string.ctrl_alt_del),
                    fontSize = 14.sp, fontWeight = FontWeight.Bold, color = Color(0xFFF6A77A), maxLines = 1,
                )
            }
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (n in 1..12) {
                Box(
                    Modifier
                        .defaultMinSize(minWidth = 52.dp, minHeight = 44.dp)
                        .background(Brand.fkey, RoundedCornerShape(10.dp))
                        .clickable(role = Role.Button) { session.tap("F$n") },
                    contentAlignment = Alignment.Center,
                ) { Text("F$n", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Brand.barMuted) }
            }
            KeyButton(stringResource(R.string.key_delete)) { session.tap("Delete") }
            KeyButton("Home") { session.tap("Home") }
            KeyButton(stringResource(R.string.key_end)) { session.tap("End") }
            KeyButton(stringResource(R.string.key_page_up)) { session.tap("PageUp") }
            KeyButton(stringResource(R.string.key_page_down)) { session.tap("PageDown") }
        }
    }
}

@Composable
private fun Latch(session: RemoteSession, title: String, code: String) {
    val on = code in session.latched
    Box(
        Modifier
            .defaultMinSize(minWidth = 54.dp, minHeight = 44.dp)
            .background(if (on) Brand.brand else Brand.key, RoundedCornerShape(10.dp))
            .clickable(role = Role.Switch) { session.toggleLatch(code) }
            .semantics { selected = on }
            .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(title, fontSize = 14.sp, fontWeight = if (on) FontWeight.Bold else FontWeight.SemiBold, color = if (on) Color.White else Brand.barText)
    }
}

@Composable
private fun KeyButton(title: String, onClick: () -> Unit) {
    Box(
        Modifier
            .defaultMinSize(minWidth = 54.dp, minHeight = 44.dp)
            .background(Brand.key, RoundedCornerShape(10.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 8.dp),
        contentAlignment = Alignment.Center,
    ) { Text(title, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Brand.barText, maxLines = 1) }
}

@Composable
private fun ArrowKey(icon: ImageVector, label: String, onClick: () -> Unit) {
    Box(
        Modifier
            .size(44.dp)
            .background(Brand.key, RoundedCornerShape(10.dp))
            .clickable(onClickLabel = label, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = null, tint = Brand.barText, modifier = Modifier.size(20.dp)) }
}
