//! tests: J09001 type-selected-from-type-variable
//! verdict: javac 27.0.1.1 reject h=d46cebe0c0c26292 compiler.err.type.var.cant.be.deref@5:31
class Base<T> { }

class Holder<T> extends Base<T.Member> { }
//~^ J09001 type-selected-from-type-variable
