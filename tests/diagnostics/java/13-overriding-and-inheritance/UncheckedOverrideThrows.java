//! tests: J13015 non-generic-override-of-generic-method
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=13e99da3b41ce48f compiler.warn.override.unchecked.thrown(compiler.misc.cant.override,-)@10:10
class Base {
    <T extends Exception> void run() throws T {}
}

class Plain extends Base {
    @Override
    void run() throws Exception {}
//       ^^^ J13015 non-generic-override-of-generic-method
}
