//! tests: J06007 missing-type-in-anonymous-class-signature
//! verdict: javac 27.0.1.1 reject h=2ed481813c744d66 compiler.err.cant.resolve(-,kindname.class)@9:13 compiler.err.cant.resolve(-,kindname.class)@12:13 compiler.err.cant.resolve(-,kindname.class)@17:23 compiler.err.cant.resolve(-,kindname.class)@20:24 compiler.err.cant.resolve(-,kindname.class)@23:32
// An anonymous class's signatures name types as a named class's do, so a
// type that resolves to nothing is reported in a field type, a method's
// return type, parameter, bound and `throws` clause.
class Holder {
    Object make() {
        return new Object() {
            MissingField field;
//          ^^^^^^^^^^^^ J06007 missing-type-in-anonymous-class-signature

            MissingReturn make() {
//          ^^^^^^^^^^^^^ J06007 missing-type-in-anonymous-class-signature
                return null;
            }

            void take(MissingParam p) {}
//                    ^^^^^^^^^^^^ J06007 missing-type-in-anonymous-class-signature

            <U extends MissingMethodBound> void bounded(U u) {}
//                     ^^^^^^^^^^^^^^^^^^ J06007 missing-type-in-anonymous-class-signature

            void fail() throws MissingThrown {}
//                             ^^^^^^^^^^^^^ J06007 missing-type-in-anonymous-class-signature
        };
    }
}
