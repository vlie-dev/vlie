//! tests: J06007 local-record-component
//! verdict: javac 27.0.1.1 reject h=ff34ebc7580028a8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:22
// A local record's components are part of its signature, so a component
// type that names nothing is reported (JLS 8.10.1).
class Holder {
    void method() {
        record Local(Missing missing, String present) {}
//                   ^^^^^^^ J06007 local-record-component
    }
}
