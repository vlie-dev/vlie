//! release: 25
//! tests: J33056 enum-class-of-an-array-default-in-another-compilation-not-found
//! compilation: J33056 J33057
//! verdict: javac 25.0.5 accept h=245677acb349a4f0 compiler.warn.unknown.enum.constant@0:0 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X, Y }
// ===== file: a/p/Ann.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
public @interface Ann { int n(); E[] many() default { E.X, E.Y }; }
// ===== file: c/q/C.java =====
// MODULE: :c -> :a, :e
package q;
import p.Ann;
public class C {
    @Ann(n = 1)
    public void m() {}
}
// ===== file: use/U.java =====
// MODULE: :use -> :a, :c
// `C` gives `Ann` a value, so javac completes `Ann` and reads the array its
// element `many` defaults to. This module holds no class file for `E`.
class U {
    q.C c;
}
