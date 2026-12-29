//! verdict: javac 27.0.1.1 reject h=12d9f68248bfaabf compiler.err.override.incompatible.ret(compiler.misc.clashes.with,-)@6:12
interface Base {
    int size();
}
interface Derived extends Base {
    String size();
    //~^ J13004 interface-overrides-interface
}
