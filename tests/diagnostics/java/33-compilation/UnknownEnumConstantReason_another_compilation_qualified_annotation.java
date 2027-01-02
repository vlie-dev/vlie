//! release: 25
//! tests: J33056 enum-class-of-an-annotation-value-in-another-compilation-not-found
//! compilation: J33056
//! verdict: javac 25.0.5 accept h=aae0d2e60606b723 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X, Y }
// ===== file: a/p/Ann.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
public @interface Ann { E e(); }
// ===== file: c/q/C.java =====
// MODULE: :c -> :a, :e
package q;
public class C {
    @p.Ann(e = p.E.Y)
    public void m() {}
}
// ===== file: use/U.java =====
// MODULE: :use -> :a, :c
// `C` writes the annotation and its value by their qualified names, and the
// class file of `C` holds them like any other. This module holds no class
// file for `E`.
class U {
    q.C c;
}
