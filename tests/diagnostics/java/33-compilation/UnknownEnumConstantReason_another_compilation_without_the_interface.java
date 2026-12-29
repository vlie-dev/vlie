//! release: 25
//! tests: J33056 enum-class-of-an-annotation-value-in-another-compilation-not-found
//! compilation: J33056
//! verdict: javac 25.0.5 accept h=28c64e5af12580f3 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X, Y, Z }
// ===== file: a/p/Ann.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
public @interface Ann { E e() default E.X; }
// ===== file: a/p/Gone.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.SOURCE)
public @interface Gone { E e(); }
// ===== file: c/p/C.java =====
// MODULE: :c -> :a, :e
package p;
public class C {
    @Ann(e = E.Y)
    public void m() {}
    @Gone(e = E.Z)
    public void n() {}
}
// ===== file: use/U.java =====
// MODULE: :use -> :c
// With no class file for `Ann` either, javac reads `E.Y` as part of
// `C.class` and completes no annotation interface; `@Gone` has `SOURCE`
// retention, so no class file holds it.
class U {
    p.C c;
}
