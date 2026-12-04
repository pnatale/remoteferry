# Called from Rust through JNI by name: keep the class and its callbacks.
-keep class com.remoteferry.android.core.NativeCore {
    native <methods>;
    public static void onEvent(java.lang.String);
    public static void onFrame(java.lang.String, byte[], int, boolean);
}
