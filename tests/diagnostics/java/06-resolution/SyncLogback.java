//! from: qos-ch/logback@021059ef logback-classic
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0cef1b38ae3c22d2
// ===== file: library/core/Appender.java =====
// MODULE: :library ->
package core;
public class Appender {}
// ===== file: app/SyncLogback.java =====
// MODULE: :app -> :library
import core.Appender;

class SyncLogback {
    Appender sink;
}
