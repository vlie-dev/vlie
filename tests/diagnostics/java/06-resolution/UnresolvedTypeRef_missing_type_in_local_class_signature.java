//! tests: J06007 missing-type-in-local-class-signature
//! verdict: javac 27.0.1.1 reject h=0c0956793b40f824 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@11:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@16:19 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@19:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@24:23 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@27:28 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@30:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@33:32
// A local class's signatures name types as a named class's do, so a type
// that resolves to nothing is reported wherever javac attributes it: its own
// type parameter's bound, a field type, a constructor's parameter, a method's
// return type, parameter, type argument, bound and `throws` clause.
import java.util.List;

class Holder {
    void method() {
        class Local<T extends MissingClassBound> {
//                            ^^^^^^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature
            MissingField field;
//          ^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature

            Local(MissingConstructorParam p) {}
//                ^^^^^^^^^^^^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature

            MissingReturn make() {
//          ^^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature
                return null;
            }

            void take(MissingParam p) {}
//                    ^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature

            void list(List<MissingArg> l) {}
//                         ^^^^^^^^^^ J06007 missing-type-in-local-class-signature

            <U extends MissingMethodBound> void bounded(U u) {}
//                     ^^^^^^^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature

            void fail() throws MissingThrown {}
//                             ^^^^^^^^^^^^^ J06007 missing-type-in-local-class-signature
        }
    }
}
