//! tests: J06007 local-enum-member-signature
//! verdict: javac 27.0.1.1 reject h=642255f69c0c5016 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:13
// A local enum's members follow its constants in the enum body, so their
// signatures are read as a local class's are.
class Holder {
    void method() {
        enum Local {
            ONE;

            MissingField field;
//          ^^^^^^^^^^^^ J06007 local-enum-member-signature

            MissingReturn make() {
//          ^^^^^^^^^^^^^ J06007 local-enum-member-signature
                return null;
            }
        }
    }
}
