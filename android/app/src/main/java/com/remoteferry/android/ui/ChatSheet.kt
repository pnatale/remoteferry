package com.remoteferry.android.ui

import android.text.format.DateFormat
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.remoteferry.android.R
import com.remoteferry.android.model.ChatLine
import com.remoteferry.android.model.RemoteSession
import java.util.Date

/** Chat with the person at the remote computer, during a session. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatSheet(session: RemoteSession, onDismiss: () -> Unit) {
    var draft by remember { mutableStateOf("") }
    val list = rememberLazyListState()
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val send = {
        session.sendChat(draft)
        draft = ""
    }
    LaunchedEffect(session.chat.size) {
        if (session.chat.isNotEmpty()) list.animateScrollToItem(session.chat.size - 1)
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = state, containerColor = Theme.colors.background) {
        Column(Modifier.fillMaxWidth().fillMaxHeight(0.85f).imePadding()) {
            Text(
                stringResource(R.string.chat_with, session.name),
                fontSize = 17.sp, fontWeight = FontWeight.Bold, color = Theme.colors.text,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
            )
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth(),
                state = list,
                contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (session.chat.isEmpty()) {
                    item {
                        Text(
                            stringResource(R.string.chat_empty, session.name),
                            fontSize = 15.sp, color = Theme.colors.muted, textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth().padding(top = 40.dp),
                        )
                    }
                }
                items(session.chat, key = { it.key }) { Bubble(session, it) }
            }
            Row(
                Modifier.fillMaxWidth().background(Theme.colors.surface).padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                TextField(
                    value = draft,
                    onValueChange = { draft = it },
                    placeholder = { Text(stringResource(R.string.message)) },
                    maxLines = 4,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { send() }),
                    shape = RoundedCornerShape(12.dp),
                    colors = fieldColors().copy(focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent),
                    modifier = Modifier.weight(1f),
                )
                IconButton(
                    onClick = send,
                    enabled = draft.isNotBlank(),
                    colors = IconButtonDefaults.iconButtonColors(
                        containerColor = Brand.brand, contentColor = Color.White,
                        disabledContainerColor = Brand.brand.copy(alpha = 0.5f), disabledContentColor = Color.White,
                    ),
                    shape = RoundedCornerShape(12.dp),
                    modifier = Modifier.size(48.dp),
                ) { Icon(Icons.AutoMirrored.Filled.Send, contentDescription = stringResource(R.string.send)) }
            }
        }
    }
}

@Composable
private fun Bubble(session: RemoteSession, line: ChatLine) {
    val context = LocalContext.current
    val who = if (line.mine) stringResource(R.string.chat_you, line.text) else "${session.name}: ${line.text}"
    Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { contentDescription = who }, horizontalArrangement = if (line.mine) Arrangement.End else Arrangement.Start) {
        Column(horizontalAlignment = if (line.mine) Alignment.End else Alignment.Start, modifier = Modifier.widthIn(max = 320.dp)) {
            Box(
                Modifier
                    .background(if (line.mine) Brand.brand else Theme.colors.surface, RoundedCornerShape(16.dp))
                    .padding(horizontal = 13.dp, vertical = 9.dp),
            ) {
                SelectionContainer { Text(line.text, fontSize = 16.sp, color = if (line.mine) Color.White else Theme.colors.text) }
            }
            Text(DateFormat.getTimeFormat(context).format(Date(line.time)), fontSize = 11.sp, color = Theme.colors.muted, modifier = Modifier.padding(top = 3.dp))
        }
    }
}
