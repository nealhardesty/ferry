# JNA finds its classes, and the callbacks and structures of the generated
# bindings, by reflection from native code: none may be renamed or removed.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.** { *; }
-keep class uniffi.ferry_ffi.** { *; }
# JNA's desktop windowing support, which Android does not have.
-dontwarn java.awt.**
