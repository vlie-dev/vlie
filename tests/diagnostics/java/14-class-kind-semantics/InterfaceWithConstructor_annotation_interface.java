//! verdict: javac 27.0.1.1 reject h=8ebc5d5d0720db14 compiler.err.expected@3:8 compiler.err.intf.meth.cant.have.body@3:11 compiler.err.missing.ret.stmt@3:12
@interface Bad {
    Bad() {}
//~^ J14003 constructor-in-annotation-interface
}
