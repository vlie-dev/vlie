//! verdict: javac 27.0.1.1 reject h=df1b098502b40d1d compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@10:10
class Base {
    void run() {}
}

class Derived extends Base {
    void run(int index) throws Exception {}

    @Override
    void run() throws Exception {}
//  ^^^^^^^^ J13006 throws-added
}
