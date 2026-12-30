//! tests: J32005 local-type-declaration
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=e1b5e4dbff2c19ea compiler.warn.dangling.doc.comment@26:15 compiler.warn.dangling.doc.comment@28:17 compiler.warn.dangling.doc.comment@30:18 compiler.warn.dangling.doc.comment@32:21 compiler.warn.dangling.doc.comment@34:16
// javac saves the comments of a local class, record, interface or enum
// once it has read the header, so one inside the header dangles. None
// before the declaration does: the last one documents it, and javac drops
// the earlier ones.
class LocalTypes {
    void m() {
        /** before the first statement */
        /** documents Single */
        class Single {}
        /** first */
        /** documents C */
        class C {}
        /** first */
        /** documents R */
        record R() {}
        /** first */
        /** documents I */
        interface I {}
        /** first */
        /** documents E */
        enum E { A }
        /** documents M */
        final /** after a modifier */ class M {}
//            ^ J32005 local-type-declaration
        class H /** before the body */ {}
//              ^ J32005 local-type-declaration
        record S /** in a record header */ () {}
//               ^ J32005 local-type-declaration
        interface J /** in an interface header */ {}
//                  ^ J32005 local-type-declaration
        enum F /** in an enum header */ { A }
//             ^ J32005 local-type-declaration
        /** dangling? */
        class Local {}
    }
}
