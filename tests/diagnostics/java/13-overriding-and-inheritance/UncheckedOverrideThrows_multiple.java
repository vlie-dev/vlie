//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=35dfab0c1f48fbc7 compiler.warn.override.unchecked.thrown(compiler.misc.cant.override,-)@9:10
class Base {
    <E extends Exception> void run() throws E {}
}

class Derived extends Base {
    @Override
    void run() throws java.io.IOException, java.sql.SQLException {}
//       ^^^ J13015 non-generic-override-of-generic-method
}
