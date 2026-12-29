//! release: 25
//! tests: J33056 enum-class-of-an-annotation-value-in-another-compilation-not-found
//! compilation: J33056 J33056 J33057 J33057
//! verdict: javac 25.0.5 accept h=648c9053c5b9c964 compiler.warn.unknown.enum.constant@0:0 compiler.warn.unknown.enum.constant@0:0 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0 compiler.warn.unknown.enum.constant.reason(compiler.misc.class.file.not.found,-)@0:0
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X, Y, Z }
// ===== file: e/p/F.java =====
// MODULE: :e ->
package p;
public enum F { ONE }
// ===== file: a/p/Meta.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
public @interface Meta { F f(); }
// ===== file: a/p/Ann.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
@Meta(f = F.ONE)
public @interface Ann { E e() default E.X; }
// ===== file: a/p/Marker.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
@Meta(f = F.ONE)
public @interface Marker { }
// ===== file: c/p/C.java =====
// MODULE: :c -> :a, :e
package p;
import static p.E.Z;
public class C {
    @Ann(e = E.Y)
    public void m() {}
    @Marker
    public void n() {}
    @Ann(e = Z)
    public void o() {}
}
// ===== file: use/U.java =====
// MODULE: :use -> :a, :c
// A class another build module compiles is a class file to the module that
// reads it. `C`'s `@Ann(e = E.Y)` and `@Ann(e = Z)`, the constant named
// through a static import, complete `Ann`, whose own `@Meta(f = F.ONE)` and
// default `E.X` javac reads too, and this module holds no class file for
// `E` or `F`. `@Marker` gives no element a value, so `Marker` isn't
// completed and its `@Meta` is never read.
class U {
    p.C c;
}
