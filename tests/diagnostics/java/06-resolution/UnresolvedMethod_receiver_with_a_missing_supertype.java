//! verdict: javac 27.0.1.1 reject h=e61ec107ddb5597f compiler.err.cant.resolve(-,kindname.class)@2:22 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@9:15 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@11:22
class Tester extends MissingTestCase {
//~^ J06007 unknown-supertype
    String name() { return "t"; }
}

class Use {
    Object probe(Tester tester) {
        tester.run();
//~^ J06005 member-of-a-class-whose-superclass-is-missing
        return tester.getClass();
//~^ J06005 member-of-a-class-whose-superclass-is-missing
    }
}
