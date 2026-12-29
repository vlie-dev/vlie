//! from: apache/nullaway@fe0a7e33 sample-app/MainActivity.java
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc5194068df4ce5c
// ===== file: library/android/app/Activity.java =====
// MODULE: :library ->
package android.app;
public class Activity {}
// ===== file: app/SyncNullaway.java =====
// MODULE: :app -> :library
import android.app.Activity;

class SyncNullaway extends Activity {
}
