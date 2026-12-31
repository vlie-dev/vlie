//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=48b4bbdfd950a3a2 compiler.warn.override.unchecked.thrown(compiler.misc.cant.override,-)@11:10
class Base {
    <E extends Exception> void run() throws E {}
}

class Derived extends Base {
    void run(int index) {}

    @Override
    void run() throws Exception {}
//       ^^^ J13015 non-generic-override-of-generic-method
}
