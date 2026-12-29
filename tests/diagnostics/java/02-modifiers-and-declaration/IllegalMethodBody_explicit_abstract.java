//! verdict: javac 27.0.1.1 reject h=b9c2845bdd8032cf compiler.err.intf.meth.cant.have.body@3:25 compiler.err.intf.meth.cant.have.body@6:26
interface Actions {
    abstract void act() {} //~ J02016 interface-abstract-method-with-body
}
@interface Label {
    abstract int value() { return 1; } //~ J14004 element-with-body
}
