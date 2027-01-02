//! xlint: classfile
//! tests: J33056 enum-class-of-a-single-static-import-in-another-compilation-not-found
//! compilation: J33056
//! verdict: javac 27.0.1.1 accept h=e4da88e86364a523 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { Y }
// ===== file: other/p/Other.java =====
// MODULE: :other ->
package p;
public enum Other { Y }
// ===== file: a/p/Policy.java =====
// MODULE: :a -> :e
package p;
public enum Policy { SOURCE }
// ===== file: a/p/Retention.java =====
// MODULE: :a -> :e
package p;
public @interface Retention { Policy value(); }
// ===== file: a/p/Ann.java =====
// MODULE: :a -> :e
package p;
// This namesake is unrelated to java.lang.annotation.Retention, so Ann is
// retained in class files with its default retention.
@Retention(Policy.SOURCE)
public @interface Ann { E e(); }
// ===== file: c/q/C.java =====
// MODULE: :c -> :a, :e, :other
package q;
import static p.Other.*;
import static p.E.Y;
public class C {
    @p.Ann(e = Y)
    public void m() {}
}
// ===== file: use/U.java =====
// MODULE: :use -> :a, :c, :other
// The single static import supplies E.Y, even though Other also declares
// Y. This compilation has Other's class file but not E's.
class U {
    q.C c;
}
