//! verdict: javac 25.0.5 reject h=60bd8020035ed1ba compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@5:20
class M {
    class Inner {
        int f() {
            return missing;
//                 ^^^^^^^ J06004 undeclared-name-in-member-class
        }
    }
}
