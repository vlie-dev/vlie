//! release: 25
//! tests: J33056 array-default-without-a-constant-in-another-compilation
//! expect: none
//! verdict: javac 25.0.5 accept h=9f064bfd9b1c8429
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X, Y }
// ===== file: a/p/Ann.java =====
// MODULE: :a -> :e
package p;
import java.lang.annotation.*;
@Retention(RetentionPolicy.RUNTIME)
public @interface Ann { int n(); E[] many() default {}; }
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
// The element `many` of `Ann` defaults to an array of no constant, so javac
// reads the class file of `Ann` and looks up nothing, though this module
// holds no class file for `E`.
class U {
    q.C c;
}
