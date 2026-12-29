//! tests: J11012 value-class-constructor
//! kotlin-module-name: models
//! verdict: javac 27.0.1.1 reject h=c420f7dcac096a90 compiler.err.invalid.mref(compiler.misc.cant.resolve.location.args,kindname.constructor)@18:33 compiler.err.invalid.mref(compiler.misc.cant.resolve.location.args,kindname.constructor)@21:29
// Java sees no constructor of a Kotlin value class, so a reference to one
// finds none, whatever function type it is for.
// ===== file: Models.kt =====
package models

@JvmInline value class Wrapped(val a: Int)
class Plain(val a: Int)
// ===== file: use/Use.java =====
package use;

import java.util.function.*;
import models.*;

class Use {
    IntFunction<Object> value = Wrapped::new;
//                              ^ J11012
    IntFunction<Object> plain = Plain::new;
    Supplier<Object> none = Wrapped::new;
//                          ^ J11012
}
