//! xlint: classfile
//! tests: J33056 enum-class-of-a-kotlin-class-annotation-value-not-found
//! compilation: J33056 J33057 J33057
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X, Y, Z }
// ===== file: a/p/Ann.kt =====
// MODULE: :a -> :e
package p

annotation class Ann(val e: E = E.X)
// ===== file: c/p/C.kt =====
// MODULE: :c -> :a, :e
package p

import p.E.Z

class C {
    @Ann(e = E.Y)
    fun m() {}

    @Ann(e = Z)
    fun n() {}
}
// ===== file: use/U.java =====
// MODULE: :use -> :a, :c
// kotlinc compiles `C` and `Ann` before javac reads their class files.
// `C`'s `@Ann(e = E.Y)` and `@Ann(e = Z)`, the constant named through an
// import, complete `Ann`, whose default `E.X` javac reads too, and this
// module holds no class file for `E`.
class U {
    p.C c;
}
