//! processors: lombok
//! verdict: javac 25.0.5 accept h=b9f7aea23e1ffaec compiler.warn.proc.messager@18:1
// ===== file: lombok.config =====
lombok.toString.callSuper = WARN
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/ToString.java =====
package lombok;
public @interface ToString { boolean callSuper() default false; }
// ===== file: p/T.java =====
package p;

import lombok.ToString;

// The configuration asks for a warning where toString skips a superclass's,
// unless callSuper says so.
@ToString
//~^ J33060 lombok-call-super-and-with-warnings
class T extends Thread {
}

@ToString(callSuper = true)
class U extends Thread {
}

@ToString
class V {
}
