//! xlint: unchecked
//! verdict: javac 27.0.1.1 reject h=41011cb14a939ec4 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@9:10
class Base {
    <E extends java.io.IOException> void run() throws E {}
}

class Derived extends Base {
    @Override
    void run() throws java.sql.SQLException, java.io.IOException {}
//  ^^^^^^^^ J13006 throws-added
}
