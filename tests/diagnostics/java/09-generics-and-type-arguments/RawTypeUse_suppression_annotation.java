//! tests: J09010 beside-suppression-annotation
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=edaf0b4df043f62f compiler.warn.raw.class.use@15:48 compiler.warn.raw.class.use@18:38
// ===== file: my/SuppressWarnings.java =====
package my;

public @interface SuppressWarnings {
    String[] value();
}

// ===== file: Adjacent.java =====
import java.util.List;

class Adjacent {
    @SuppressWarnings("rawtypes") List covered;List next;
//                                             ^^^^ J09010 beside-suppression-annotation
    @java.lang.SuppressWarnings("rawtypes") List qualified;
    @my.SuppressWarnings("rawtypes") List other;
//                                   ^^^^ J09010 beside-suppression-annotation
}
