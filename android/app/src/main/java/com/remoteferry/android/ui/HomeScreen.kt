package com.remoteferry.android.ui

import android.text.format.DateUtils
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.remoteferry.android.R
import com.remoteferry.android.core.NativeCore
import com.remoteferry.android.model.AppModel
import com.remoteferry.android.model.Contact

/** Home: connect by ID, Recent / Address book. Two columns on tablets. */
@Composable
fun HomeScreen(model: AppModel, onSettings: () -> Unit) {
    var adding by remember { mutableStateOf(false) }
    BoxWithConstraints(Modifier.fillMaxSize().background(Theme.colors.background)) {
        val wide = maxWidth >= 720.dp
        Column(Modifier.fillMaxSize()) {
            Header(model, wide, onSettings)
            val insets = WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)
            if (wide) {
                Row(
                    Modifier.fillMaxSize().windowInsetsPadding(insets).padding(horizontal = 28.dp, vertical = 24.dp),
                    horizontalArrangement = Arrangement.spacedBy(20.dp),
                ) {
                    Column(Modifier.width(380.dp).fillMaxSize(), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                        ConnectCard(model)
                        TipCard(model)
                        Spacer(Modifier.weight(1f))
                        Footer(wide = true)
                    }
                    ListCard(model, wide = true, onAdd = { adding = true }, modifier = Modifier.weight(1f))
                }
            } else {
                Column(
                    Modifier.fillMaxSize().windowInsetsPadding(insets).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    ConnectCard(model)
                    ListCard(model, wide = false, onAdd = { adding = true }, modifier = Modifier.weight(1f))
                    Footer(wide = false)
                }
            }
        }
    }
    if (adding) AddContactDialog(model) { adding = false }
}

@Composable
private fun Header(model: AppModel, wide: Boolean, onSettings: () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .background(Theme.colors.header)
            .windowInsetsPadding(WindowInsets.statusBars)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
            .padding(start = if (wide) 28.dp else 16.dp, end = if (wide) 20.dp else 8.dp, top = 8.dp, bottom = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Image(painterResource(R.drawable.logo), contentDescription = null, modifier = Modifier.size(30.dp))
            Text("RemoteFerry", color = Color.White, fontSize = 20.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 10.dp))
            Spacer(Modifier.weight(1f))
            if (wide) StatusPill(model.status)
            IconButton(onClick = onSettings, modifier = Modifier.size(48.dp)) {
                Icon(Icons.Outlined.Settings, contentDescription = stringResource(R.string.settings), tint = Color.White)
            }
        }
        if (!wide) StatusPill(model.status)
    }
}

@Composable
private fun StatusPill(status: String) {
    val (color, text) = when (status) {
        "online" -> Brand.online to stringResource(R.string.status_online)
        "offline" -> Brand.warn to stringResource(R.string.status_offline)
        else -> Brand.idle to stringResource(R.string.status_connecting)
    }
    Row(
        Modifier.background(Color.White.copy(alpha = 0.1f), CircleShape).padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(8.dp).background(color, CircleShape))
        Text(text, color = Color.White, fontSize = 13.sp, modifier = Modifier.padding(start = 8.dp))
    }
}

/** Keep only digits, shown in groups of three. */
private fun groupId(raw: String): String = raw.filter { it.isDigit() }.take(9).chunked(3).joinToString(" ")

@Composable
private fun ConnectCard(model: AppModel) {
    var id by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val focus = LocalFocusManager.current
    val digits = id.text.count { it.isDigit() }
    val connect = {
        if (digits == 9) {
            focus.clearFocus()
            model.requestConnect(id.text)
        }
    }
    Card {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SectionLabel(stringResource(R.string.control_remote))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                val label = stringResource(R.string.partner_id)
                OutlinedTextField(
                    value = id,
                    onValueChange = { v ->
                        val g = groupId(v.text)
                        id = TextFieldValue(g, TextRange(g.length))
                    },
                    placeholder = { Text(label, style = Theme.mono(18.sp), color = Theme.colors.muted) },
                    textStyle = Theme.mono(18.sp).copy(color = Theme.colors.text),
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    keyboardActions = KeyboardActions(onDone = { connect() }, onGo = { connect() }),
                    shape = RoundedCornerShape(12.dp),
                    colors = fieldColors(),
                    modifier = Modifier.weight(1f).semantics { contentDescription = label },
                )
                PrimaryButton(
                    stringResource(R.string.connect),
                    onClick = connect,
                    enabled = digits == 9,
                    modifier = Modifier.alpha(if (digits == 9) 1f else 0.85f),
                )
            }
        }
    }
}

@Composable
fun fieldColors() = TextFieldDefaults.colors(
    focusedContainerColor = Theme.colors.input,
    unfocusedContainerColor = Theme.colors.input,
    disabledContainerColor = Theme.colors.input,
    focusedIndicatorColor = Brand.brand,
    unfocusedIndicatorColor = Theme.colors.border,
    cursorColor = Brand.brand,
)

@Composable
private fun TipCard(model: AppModel) {
    Card(padding = 20.dp) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SectionLabel(stringResource(R.string.controls))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier.size(44.dp).background(Theme.colors.avatarBackground, RoundedCornerShape(12.dp)),
                    contentAlignment = Alignment.Center,
                ) { Icon(Icons.Outlined.TouchApp, contentDescription = null, tint = Theme.colors.avatarText) }
                Column(Modifier.padding(start = 12.dp)) {
                    Text(
                        stringResource(if (model.prefs.touchMode == "direct") R.string.mode_direct else R.string.mode_trackpad),
                        fontSize = 15.sp, fontWeight = FontWeight.Bold, color = Theme.colors.text,
                    )
                    Text(stringResource(R.string.tip_hardware), fontSize = 13.sp, color = Theme.colors.muted)
                }
            }
            TextButton(onClick = { model.showGestures = true }) {
                Text(stringResource(R.string.review_gestures), fontWeight = FontWeight.Bold, color = Theme.colors.link)
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ListCard(model: AppModel, wide: Boolean, onAdd: () -> Unit, modifier: Modifier) {
    var book by rememberSaveable { mutableStateOf(false) }
    var search by rememberSaveable { mutableStateOf("") }
    val shape = RoundedCornerShape(16.dp)
    Column(
        modifier
            .fillMaxWidth()
            .background(Theme.colors.surface, shape)
            .border(1.dp, Theme.colors.border, shape)
            .padding(top = 16.dp, start = 16.dp, end = 16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            SingleChoiceSegmentedButtonRow(Modifier.weight(1f)) {
                SegmentedButton(
                    selected = !book, onClick = { book = false },
                    shape = SegmentedButtonDefaults.itemShape(0, 2),
                    colors = segmentColors(),
                    icon = {},
                ) { Text(stringResource(R.string.recent)) }
                SegmentedButton(
                    selected = book, onClick = { book = true },
                    shape = SegmentedButtonDefaults.itemShape(1, 2),
                    colors = segmentColors(),
                    icon = {},
                ) { Text(stringResource(R.string.address_book)) }
            }
            SecondaryButton(stringResource(R.string.add), onClick = onAdd)
        }
        TextField(
            value = search,
            onValueChange = { search = it },
            leadingIcon = { Icon(Icons.Outlined.Search, contentDescription = null, tint = Theme.colors.muted) },
            placeholder = { Text(stringResource(R.string.search_hint), color = Theme.colors.muted) },
            singleLine = true,
            shape = RoundedCornerShape(12.dp),
            colors = fieldColors().copy(focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent),
            modifier = Modifier.fillMaxWidth().border(1.dp, Theme.colors.border, RoundedCornerShape(12.dp)),
        )
        val q = search.lowercase().filterNot { it.isWhitespace() }
        var rows = model.contacts.filter { if (book) it.saved else it.lastUsed != null }
        if (q.isNotEmpty()) rows = rows.filter { it.name.lowercase().filterNot { c -> c.isWhitespace() }.contains(q) || it.id.contains(q) }
        rows = if (!book) rows.sortedByDescending { it.lastUsed ?: 0 }
        else rows.sortedWith(compareBy<Contact> { !it.favorite }.thenBy(String.CASE_INSENSITIVE_ORDER) { it.name })
        if (rows.isEmpty()) {
            Text(
                stringResource(
                    when {
                        search.isNotEmpty() -> R.string.no_results
                        !book -> R.string.empty_recent
                        else -> R.string.empty_book
                    },
                ),
                fontSize = 14.sp,
                color = Theme.colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().heightIn(min = 120.dp).padding(top = 40.dp),
            )
        } else {
            LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
                items(rows, key = { it.id }) { c ->
                    ContactRow(model, c, wide)
                    HorizontalDivider(color = Theme.colors.border)
                }
            }
        }
    }
}

@Composable
private fun segmentColors() = SegmentedButtonDefaults.colors(
    activeContainerColor = Theme.colors.avatarBackground,
    activeContentColor = Theme.colors.text,
    inactiveContainerColor = Theme.colors.input,
    inactiveContentColor = Theme.colors.muted,
    activeBorderColor = Theme.colors.border,
    inactiveBorderColor = Theme.colors.border,
)

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ContactRow(model: AppModel, contact: Contact, wide: Boolean) {
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    val isOnline = model.online?.contains(contact.id)
    val connectLabel = stringResource(R.string.connect_to, contact.name)
    Box {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier
                    .weight(1f)
                    .combinedClickable(
                        onClickLabel = connectLabel,
                        onLongClickLabel = stringResource(R.string.more_actions),
                        onClick = { model.requestConnect(contact.id) },
                        onLongClick = { menu = true },
                    )
                    .padding(vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box {
                    Box(
                        Modifier.size(44.dp).background(Theme.colors.avatarBackground, RoundedCornerShape(12.dp)),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(initials(contact.name), fontSize = 15.sp, fontWeight = FontWeight.Bold, color = Theme.colors.avatarText)
                    }
                    if (isOnline != null) {
                        Box(
                            Modifier
                                .align(Alignment.BottomEnd)
                                .offset(3.dp, 3.dp)
                                .size(12.dp)
                                .background(Theme.colors.surface, CircleShape)
                                .padding(2.dp)
                                .background(if (isOnline) Color(0xFF1F9D55) else Brand.idle, CircleShape),
                        )
                    }
                }
                Column(Modifier.padding(start = 12.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(contact.name, fontSize = 16.sp, fontWeight = FontWeight.Bold, color = Theme.colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Row {
                        Text(NativeCore.format(contact.id) ?: contact.id, style = Theme.mono(13.sp), color = Theme.colors.muted, maxLines = 1, softWrap = false)
                        if (isOnline != null) {
                            Text(" · ", fontSize = 13.sp, color = Theme.colors.muted)
                            Text(
                                stringResource(if (isOnline) R.string.online else R.string.offline),
                                fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false,
                                color = if (isOnline) Theme.colors.ok else Theme.colors.muted,
                            )
                        }
                        meta(contact)?.let {
                            Text(" · $it", fontSize = 13.sp, color = Theme.colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            IconButton(onClick = { model.toggleFavorite(contact.id) }) {
                Icon(
                    if (contact.favorite) Icons.Filled.Star else Icons.Outlined.StarOutline,
                    contentDescription = stringResource(if (contact.favorite) R.string.unfavorite else R.string.favorite),
                    tint = if (contact.favorite) Theme.colors.star else Theme.colors.muted,
                )
            }
            if (wide) SecondaryButton(stringResource(R.string.connect), onClick = { model.requestConnect(contact.id) })
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text(stringResource(R.string.rename)) }, onClick = { menu = false; renaming = true })
            DropdownMenuItem(text = { Text(stringResource(R.string.delete), color = Theme.colors.danger) }, onClick = { menu = false; model.remove(contact.id) })
        }
    }
    if (renaming) RenameDialog(contact.name, onSave = { model.rename(contact.id, it) }, onDismiss = { renaming = false })
}

private fun initials(name: String): String {
    val words = name.split(" ").filter { it.firstOrNull()?.isLetter() == true }
    if (words.isEmpty()) return name.take(2)
    return words.take(2).joinToString("") { it.first().uppercase() }
}

@Composable
private fun meta(c: Contact): String? {
    val d = c.lastUsed ?: return null
    var s = DateUtils.getRelativeTimeSpanString(d, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()
    if (c.connections > 1) s += " · " + pluralStringResource(R.plurals.connections, c.connections, c.connections)
    return s
}

@Composable
private fun Footer(wide: Boolean) {
    Row(
        Modifier.fillMaxWidth().padding(bottom = 4.dp),
        horizontalArrangement = if (wide) Arrangement.Start else Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.Lock, contentDescription = null, tint = Theme.colors.muted, modifier = Modifier.size(14.dp))
        Text(stringResource(R.string.e2e), fontSize = 12.sp, color = Theme.colors.muted, modifier = Modifier.padding(start = 6.dp))
    }
}

@Composable
private fun AddContactDialog(model: AppModel, onDismiss: () -> Unit) {
    var id by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val idError = stringResource(R.string.error_id_digits)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.add_to_book)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                OutlinedTextField(
                    value = id, onValueChange = { id = groupId(it) },
                    label = { Text(stringResource(R.string.partner_id)) },
                    textStyle = Theme.mono(17.sp), singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                )
                OutlinedTextField(
                    value = name, onValueChange = { name = it },
                    label = { Text(stringResource(R.string.name_optional)) }, singleLine = true,
                )
                error?.let { Text(it, color = Theme.colors.danger, fontSize = 14.sp) }
            }
        },
        confirmButton = {
            TextButton(onClick = { if (model.addContact(id, name)) onDismiss() else error = idError }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun RenameDialog(current: String, onSave: (String) -> Unit, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf(current) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.rename)) },
        text = {
            OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(stringResource(R.string.name)) }, singleLine = true)
        },
        confirmButton = { TextButton(onClick = { onSave(name); onDismiss() }) { Text(stringResource(R.string.save)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
