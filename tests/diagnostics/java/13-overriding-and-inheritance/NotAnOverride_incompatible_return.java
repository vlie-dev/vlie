//! release: 21
//! verdict: javac 25.0.5 reject h=047eb3de0ec26baf compiler.err.method.does.not.override.superclass@8:5 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@8:22
class Base {
    int size() { return 1; }
}

class Child extends Base {
    @Override String size() { return ""; }
//  ^ J13012 incompatible-result-overrides-nothing
//                   ^ J13004 incompatible-return-type
}
