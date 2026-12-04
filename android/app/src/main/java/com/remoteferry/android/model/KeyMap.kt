package com.remoteferry.android.model

import android.view.KeyEvent

/**
 * Characters and Android key codes to `KeyboardEvent.code` (physical keys).
 * The host's own layout turns them into characters, as on the desktop: with a
 * US or Italian layout on the host, letters, digits, space and the common
 * punctuation come out right.
 */
object KeyMap {
    /** A character from the on-screen keyboard: (code, shift). */
    fun code(ch: Char): Pair<String, Boolean>? {
        when (ch) {
            '\n', '\r' -> return "Enter" to false
            '\t' -> return "Tab" to false
            ' ' -> return "Space" to false
        }
        if (ch in 'a'..'z') return "Key${ch.uppercaseChar()}" to false
        if (ch in 'A'..'Z') return "Key$ch" to true
        if (ch in '0'..'9') return "Digit$ch" to false
        return us[ch]
    }

    private val us: Map<Char, Pair<String, Boolean>> = mapOf(
        '-' to ("Minus" to false), '_' to ("Minus" to true), '=' to ("Equal" to false), '+' to ("Equal" to true),
        '[' to ("BracketLeft" to false), '{' to ("BracketLeft" to true), ']' to ("BracketRight" to false), '}' to ("BracketRight" to true),
        '\\' to ("Backslash" to false), '|' to ("Backslash" to true), ';' to ("Semicolon" to false), ':' to ("Semicolon" to true),
        '\'' to ("Quote" to false), '"' to ("Quote" to true), ',' to ("Comma" to false), '<' to ("Comma" to true),
        '.' to ("Period" to false), '>' to ("Period" to true), '/' to ("Slash" to false), '?' to ("Slash" to true),
        '`' to ("Backquote" to false), '~' to ("Backquote" to true),
        '!' to ("Digit1" to true), '@' to ("Digit2" to true), '#' to ("Digit3" to true), '$' to ("Digit4" to true),
        '%' to ("Digit5" to true), '^' to ("Digit6" to true), '&' to ("Digit7" to true), '*' to ("Digit8" to true),
        '(' to ("Digit9" to true), ')' to ("Digit0" to true),
    )

    /** A hardware key (USB / Bluetooth keyboard, or the emulator's). */
    fun code(keyCode: Int): String? {
        if (keyCode in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z) return "Key" + ('A' + (keyCode - KeyEvent.KEYCODE_A))
        if (keyCode in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9) return "Digit" + (keyCode - KeyEvent.KEYCODE_0)
        if (keyCode in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12) return "F" + (keyCode - KeyEvent.KEYCODE_F1 + 1)
        if (keyCode in KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_9) return "Numpad" + (keyCode - KeyEvent.KEYCODE_NUMPAD_0)
        return hw[keyCode]
    }

    private val hw: Map<Int, String> = mapOf(
        KeyEvent.KEYCODE_ENTER to "Enter", KeyEvent.KEYCODE_ESCAPE to "Escape", KeyEvent.KEYCODE_DEL to "Backspace",
        KeyEvent.KEYCODE_TAB to "Tab", KeyEvent.KEYCODE_SPACE to "Space", KeyEvent.KEYCODE_MINUS to "Minus",
        KeyEvent.KEYCODE_EQUALS to "Equal", KeyEvent.KEYCODE_LEFT_BRACKET to "BracketLeft",
        KeyEvent.KEYCODE_RIGHT_BRACKET to "BracketRight", KeyEvent.KEYCODE_BACKSLASH to "Backslash",
        KeyEvent.KEYCODE_SEMICOLON to "Semicolon", KeyEvent.KEYCODE_APOSTROPHE to "Quote", KeyEvent.KEYCODE_GRAVE to "Backquote",
        KeyEvent.KEYCODE_COMMA to "Comma", KeyEvent.KEYCODE_PERIOD to "Period", KeyEvent.KEYCODE_SLASH to "Slash",
        KeyEvent.KEYCODE_CAPS_LOCK to "CapsLock", KeyEvent.KEYCODE_SYSRQ to "PrintScreen", KeyEvent.KEYCODE_SCROLL_LOCK to "ScrollLock",
        KeyEvent.KEYCODE_BREAK to "Pause", KeyEvent.KEYCODE_INSERT to "Insert", KeyEvent.KEYCODE_MOVE_HOME to "Home",
        KeyEvent.KEYCODE_PAGE_UP to "PageUp", KeyEvent.KEYCODE_FORWARD_DEL to "Delete", KeyEvent.KEYCODE_MOVE_END to "End",
        KeyEvent.KEYCODE_PAGE_DOWN to "PageDown", KeyEvent.KEYCODE_DPAD_RIGHT to "ArrowRight", KeyEvent.KEYCODE_DPAD_LEFT to "ArrowLeft",
        KeyEvent.KEYCODE_DPAD_DOWN to "ArrowDown", KeyEvent.KEYCODE_DPAD_UP to "ArrowUp",
        KeyEvent.KEYCODE_CTRL_LEFT to "ControlLeft", KeyEvent.KEYCODE_SHIFT_LEFT to "ShiftLeft", KeyEvent.KEYCODE_ALT_LEFT to "AltLeft",
        KeyEvent.KEYCODE_META_LEFT to "MetaLeft", KeyEvent.KEYCODE_CTRL_RIGHT to "ControlRight", KeyEvent.KEYCODE_SHIFT_RIGHT to "ShiftRight",
        KeyEvent.KEYCODE_ALT_RIGHT to "AltRight", KeyEvent.KEYCODE_META_RIGHT to "MetaRight",
        KeyEvent.KEYCODE_NUMPAD_ENTER to "NumpadEnter", KeyEvent.KEYCODE_NUMPAD_ADD to "NumpadAdd",
        KeyEvent.KEYCODE_NUMPAD_SUBTRACT to "NumpadSubtract", KeyEvent.KEYCODE_NUMPAD_MULTIPLY to "NumpadMultiply",
        KeyEvent.KEYCODE_NUMPAD_DIVIDE to "NumpadDivide", KeyEvent.KEYCODE_NUMPAD_DOT to "NumpadDecimal",
        KeyEvent.KEYCODE_NUM_LOCK to "NumLock",
    )
}
