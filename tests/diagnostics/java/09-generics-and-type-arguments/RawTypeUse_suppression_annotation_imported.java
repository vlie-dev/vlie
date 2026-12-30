//! tests: J09010 beside-suppression-annotation
//! varies: a single-type import names the other annotation
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=02aa575d29a36788 compiler.warn.raw.class.use@17:35
// ===== file: my/SuppressWarnings.java =====
package my;

public @interface SuppressWarnings {
    String[] value();
}

// ===== file: Imported.java =====
import java.util.List;
import my.SuppressWarnings;

class Imported {
    @SuppressWarnings("rawtypes") List other;
//                                ^^^^ J09010 beside-suppression-annotation
    @java.lang.SuppressWarnings("rawtypes") List qualified;
}
