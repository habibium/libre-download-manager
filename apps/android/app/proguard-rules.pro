# JNA finds these from native code and by reflection.
-dontwarn java.awt.**
-keep class com.sun.jna.* { *; }
-keep class * implements com.sun.jna.Library { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class * extends com.sun.jna.Structure { *; }

# Called from Rust.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
