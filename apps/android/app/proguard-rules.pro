# Keep runtime annotations (critical for JNA @Structure.FieldOrder reflection in R8 full mode)
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod

# Keep JNA & UniFFI native bridge classes, fields, methods, and callbacks intact
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class * extends com.sun.jna.Structure { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class uniffi.core_uniffi.** { *; }

# Keep WorkManager worker constructor
-keep class com.cooldog.flomo.worker.SyncWorker { *; }

# Keep RoomDatabase subclass no-arg constructors (Room 2.6.x bundled consumer rules
# omit <init>() under AGP 9 / R8 full mode, causing WorkDatabase_Impl NoSuchMethodException)
-keep class * extends androidx.room.RoomDatabase {
    <init>();
}

-dontwarn java.awt.**
-dontwarn javax.swing.**
-dontwarn com.sun.jna.**
