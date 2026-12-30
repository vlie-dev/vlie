//! verdict: javac 27.0.1.1 reject h=79843f9a73961094 compiler.err.cant.extend.intf.annotation@3:28
@interface Base { }
@interface Derived extends Base { }
//~^ J15036 extends-clause
