//! tests: J06007 qualified-type-in-body-class-signature
//! verdict: javac 27.0.1.1 reject h=c61735da5bcd0b62 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@16:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@18:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@20:16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@22:14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@24:14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@27:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@33:17
// A qualified type in a local or anonymous class's signature reads its head
// in the class's scope (JLS 6.5.5.2): a member type that a class, or a type
// variable's bound, doesn't declare is reported at its name, and a type an
// existing package doesn't hold likewise.
import java.util.Map;

class Holder<T extends Holder.Base> {
    static class Base {
        static class Nested {}
    }

    void method() {
        class Local<G extends Base> {
            java.util.Nope packaged;
//                    ^^^^ J06007 qualified-type-in-body-class-signature
            Base.Missing member;
//               ^^^^^^^ J06007 qualified-type-in-body-class-signature
            Map.Nope imported;
//              ^^^^ J06007 qualified-type-in-body-class-signature
            T.Missing enclosingVariable;
//            ^^^^^^^ J06007 qualified-type-in-body-class-signature
            G.Missing ownVariable;
//            ^^^^^^^ J06007 qualified-type-in-body-class-signature

            <M extends Base> M.Gone methodVariable() {
//                             ^^^^ J06007 qualified-type-in-body-class-signature
                return null;
            }
        }
        Object anonymous = new Object() {
            Base.Missing member;
//               ^^^^^^^ J06007 qualified-type-in-body-class-signature
        };
    }
}
