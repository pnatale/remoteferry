package com.remoteferry.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Mouse
import androidx.compose.material.icons.outlined.OpenWith
import androidx.compose.material.icons.outlined.PanTool
import androidx.compose.material.icons.outlined.Swipe
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material.icons.outlined.ZoomOutMap
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.remoteferry.android.BuildConfig
import com.remoteferry.android.R
import com.remoteferry.android.core.NativeCore
import com.remoteferry.android.model.AppModel

/** "Password for Office (222 333 444)". */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PasswordSheet(model: AppModel) {
    val req = model.passwordRequest ?: return
    var reveal by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = { model.cancelPassword() }, sheetState = state, containerColor = Theme.colors.surface) {
        Column(
            Modifier
                .fillMaxWidth()
                .imePadding()
                .padding(start = 20.dp, end = 20.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            Row(verticalAlignment = Alignment.Top) {
                Box(
                    Modifier.size(48.dp).background(Theme.colors.avatarBackground, RoundedCornerShape(14.dp)),
                    contentAlignment = Alignment.Center,
                ) { Icon(Icons.Outlined.Lock, contentDescription = null, tint = Theme.colors.avatarText) }
                Column(Modifier.padding(start = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    val shownId = NativeCore.format(req.id) ?: req.id
                    val title = buildAnnotatedString {
                        if (req.name == shownId) {
                            append(stringResource(R.string.password_for, ""))
                            withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(shownId) }
                        } else {
                            append(stringResource(R.string.password_for, req.name) + " ")
                            withStyle(SpanStyle(fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)) { append("($shownId)") }
                        }
                    }
                    Text(title, fontSize = 19.sp, fontWeight = FontWeight.Bold, color = Theme.colors.text)
                    Text(stringResource(R.string.password_help), fontSize = 14.sp, color = Theme.colors.muted)
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(
                    value = req.password,
                    onValueChange = { v -> model.passwordRequest = model.passwordRequest?.copy(password = v) },
                    label = { Text(stringResource(R.string.password)) },
                    textStyle = Theme.mono(20.sp).copy(color = Theme.colors.text),
                    singleLine = true,
                    isError = req.error != null,
                    visualTransformation = if (reveal) VisualTransformation.None else PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go, autoCorrectEnabled = false),
                    keyboardActions = KeyboardActions(onGo = { model.submitPassword() }),
                    trailingIcon = {
                        IconButton(onClick = { reveal = !reveal }) {
                            Icon(
                                if (reveal) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility,
                                contentDescription = stringResource(if (reveal) R.string.hide_password else R.string.show_password),
                            )
                        }
                    },
                    shape = RoundedCornerShape(12.dp),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                )
                req.error?.let { Text(it, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Theme.colors.danger) }
            }

            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.remember_password), fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Theme.colors.text)
                    Text(stringResource(R.string.remember_password_detail), fontSize = 13.sp, color = Theme.colors.muted)
                }
                Switch(
                    checked = req.remember,
                    onCheckedChange = { on -> model.passwordRequest = model.passwordRequest?.copy(remember = on) },
                    colors = SwitchDefaults.colors(checkedTrackColor = Brand.brand),
                )
            }

            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                SecondaryButton(stringResource(R.string.cancel), onClick = { model.cancelPassword() }, height = 52.dp)
                PrimaryButton(
                    "",
                    onClick = { model.submitPassword() },
                    enabled = req.password.isNotEmpty() && !req.busy,
                    modifier = Modifier.weight(1f),
                ) {
                    if (req.busy) {
                        CircularProgressIndicator(color = Color.White, strokeWidth = 2.dp, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.size(8.dp))
                    }
                    Text(stringResource(if (req.busy) R.string.connecting else R.string.connect), fontSize = 16.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
    }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
}

/** First launch: how the touch screen drives the remote pointer. */
@Composable
fun GesturesScreen(model: AppModel) {
    var mode by remember { mutableStateOf(model.prefs.touchMode) }
    val direct = mode == "direct"
    StatusBarIcons(lightIcons = androidx.compose.foundation.isSystemInDarkTheme())
    Box(Modifier.fillMaxSize().background(Theme.colors.background).windowInsetsPadding(WindowInsets.safeDrawing)) {
        Column(
            Modifier
                .align(Alignment.TopCenter)
                .widthIn(max = 560.dp)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp, vertical = 32.dp),
            verticalArrangement = Arrangement.spacedBy(22.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.how_to), fontSize = 12.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.9.sp, color = Theme.colors.link)
                Text(stringResource(if (direct) R.string.gestures_title_direct else R.string.gestures_title_trackpad), fontSize = 28.sp, fontWeight = FontWeight.Bold, color = Theme.colors.text)
                Text(stringResource(if (direct) R.string.gestures_intro_direct else R.string.gestures_intro_trackpad), fontSize = 15.sp, color = Theme.colors.muted)
            }
            Column(
                Modifier
                    .background(Theme.colors.surface, RoundedCornerShape(16.dp))
                    .border(1.dp, Theme.colors.border, RoundedCornerShape(16.dp))
                    .padding(horizontal = 16.dp),
            ) {
                GestureRow(Icons.Outlined.TouchApp, stringResource(R.string.g_tap), stringResource(R.string.g_tap_detail))
                GestureRow(Icons.Outlined.PanTool, stringResource(R.string.g_hold), stringResource(R.string.g_hold_detail))
                GestureRow(Icons.Outlined.Swipe, stringResource(R.string.g_two), stringResource(R.string.g_two_detail))
                GestureRow(Icons.Outlined.ZoomOutMap, stringResource(R.string.g_pinch), stringResource(R.string.g_pinch_detail))
                GestureRow(
                    Icons.Outlined.OpenWith,
                    stringResource(if (direct) R.string.g_drag_direct else R.string.g_drag),
                    stringResource(if (direct) R.string.g_drag_direct_detail else R.string.g_drag_detail),
                    last = true,
                )
            }
            TouchModePicker(mode) {
                mode = it
                model.prefs.touchMode = it
            }
            PrimaryButton(stringResource(R.string.got_it), onClick = { model.gesturesSeen() }, height = 54.dp, modifier = Modifier.fillMaxWidth().padding(top = 8.dp))
            Text(stringResource(R.string.gestures_later), fontSize = 13.sp, color = Theme.colors.muted, modifier = Modifier.align(Alignment.CenterHorizontally))
        }
    }
}

@Composable
private fun GestureRow(icon: ImageVector, title: String, detail: String, last: Boolean = false) {
    Column {
        Row(Modifier.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier.size(52.dp).background(Theme.colors.avatarBackground, RoundedCornerShape(14.dp)),
                contentAlignment = Alignment.Center,
            ) { Icon(icon, contentDescription = null, tint = Theme.colors.avatarText) }
            Column(Modifier.padding(start = 14.dp)) {
                Text(title, fontSize = 16.sp, fontWeight = FontWeight.Bold, color = Theme.colors.text)
                Text(detail, fontSize = 14.sp, color = Theme.colors.muted)
            }
        }
        if (!last) HorizontalDivider(color = Theme.colors.border)
    }
}

@Composable
fun TouchModePicker(mode: String, onChange: (String) -> Unit) {
    val colors = SegmentedButtonDefaults.colors(
        activeContainerColor = Theme.colors.avatarBackground, activeContentColor = Theme.colors.text,
        inactiveContainerColor = Theme.colors.input, inactiveContentColor = Theme.colors.muted,
    )
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        SegmentedButton(selected = mode != "direct", onClick = { onChange("trackpad") }, shape = SegmentedButtonDefaults.itemShape(0, 2), colors = colors, icon = {}) {
            Text(stringResource(R.string.mode_trackpad))
        }
        SegmentedButton(selected = mode == "direct", onClick = { onChange("direct") }, shape = SegmentedButtonDefaults.itemShape(1, 2), colors = colors, icon = {}) {
            Text(stringResource(R.string.mode_direct))
        }
    }
}

@Composable
fun SettingsScreen(model: AppModel, onClose: () -> Unit) {
    var touch by remember { mutableStateOf(model.prefs.touchMode) }
    var server by remember { mutableStateOf(model.prefs.server) }
    val uri = LocalUriHandler.current
    val close = {
        model.prefs.server = server.trim()
        onClose()
    }
    Column(Modifier.fillMaxSize().background(Theme.colors.background)) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(Theme.colors.header)
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = close) {
                Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = stringResource(R.string.back), tint = Color.White)
            }
            Text(stringResource(R.string.settings), color = Color.White, fontSize = 18.sp, fontWeight = FontWeight.Bold)
        }
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .navigationBarsPadding()
                .imePadding()
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Card {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    SectionLabel(stringResource(R.string.session))
                    Text(stringResource(R.string.touch_controls), fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Theme.colors.text)
                    TouchModePicker(touch) {
                        touch = it
                        model.prefs.touchMode = it
                    }
                    TextButton(onClick = { model.showGestures = true; close() }) {
                        Icon(Icons.Outlined.Mouse, contentDescription = null, tint = Theme.colors.link)
                        Text(stringResource(R.string.review_gestures), color = Theme.colors.link, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 8.dp))
                    }
                }
            }
            Card {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionLabel(stringResource(R.string.server))
                    OutlinedTextField(
                        value = server,
                        onValueChange = { server = it },
                        placeholder = { Text(NativeCore.DEFAULT_SERVER, color = Theme.colors.muted) },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Text(stringResource(R.string.server_help), fontSize = 13.sp, color = Theme.colors.muted)
                }
            }
            Card {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row {
                        Text(stringResource(R.string.version), color = Theme.colors.text, modifier = Modifier.weight(1f))
                        Text(BuildConfig.VERSION_NAME, color = Theme.colors.muted)
                    }
                    TextButton(onClick = { uri.openUri("https://remoteferry.com") }) {
                        Text("remoteferry.com", color = Theme.colors.link, fontWeight = FontWeight.Bold)
                    }
                    TextButton(onClick = { uri.openUri("https://remoteferry.com/privacy.html") }) {
                        Text(stringResource(R.string.privacy_policy), color = Theme.colors.link, fontWeight = FontWeight.Bold)
                    }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}
