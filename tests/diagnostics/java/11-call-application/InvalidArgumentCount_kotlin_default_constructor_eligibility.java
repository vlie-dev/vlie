//! kotlin-module-name: models
//! verdict: javac 27.0.1.1 reject h=69b9e788aaa3f070 compiler.err.cant.apply.symbol(compiler.misc.report.access,kindname.constructor)@33:9 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.constructor)@35:9 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.constructor)@36:9 compiler.err.abstract.cant.be.instantiated@37:9 compiler.err.report.access@38:9
// ===== file: Models.kt =====
package models

sealed class Shape(val a: Int = 0)
@JvmInline value class Wrapped(val a: Int = 0)
class Declared(val a: Int = 0) {
    constructor() : this(1)
}
open class Guarded protected constructor(val a: Int = 0)
class Internal internal constructor(val a: Int = 0)
sealed class Empty
// ===== file: Use.java =====
package use;

import models.*;

class Sub extends Guarded {
    Sub() { super(); }
}

class SubArgument extends Guarded {
    SubArgument() { super(1); }
}

class Use {
    void create() {
        new Declared();
        new Internal();
        new Internal(1);
        new Guarded() {};
        new Guarded(); //~ J04001 kotlin-default-constructor
        // javac finds no constructor of a value class at all.
        new Wrapped(); //~ J06005 kotlin-value-class
        new Wrapped(1); //~ J06005 kotlin-value-class
        new Shape(); //~ J14008 sealed-kotlin-class
        new Empty() {}; //~ J04001 kotlin-default-constructor
    }
}
