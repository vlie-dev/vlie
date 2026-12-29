//! tests: J32005 after-enum-constant-name
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=fa26a9ece6cc9da5 compiler.warn.dangling.doc.comment@18:40 compiler.warn.dangling.doc.comment@20:15 compiler.warn.dangling.doc.comment@20:38
// javac's `enumeratorDeclaration` saves the comments it has queued once it
// has read a constant's name, before it queues the one after the name, which
// nothing then reports. One in the constant's arguments or after them still
// dangles.
class Constants {
    enum Plain {
        /** Documented. */
        ONE/** after a name */,
        /** Documented. */
        TWO/** after the last name */
    }

    enum WithArguments {
        ONE/** after a name */,
        TWO/** before the arguments */(/** in the arguments */1),
//                                     ^ J32005 after-enum-constant-name
        THREE(/** first argument */2)/** after the arguments */;
//            ^ J32005 after-enum-constant-name
//                                   ^ J32005 after-enum-constant-name

        WithArguments(int i) { }

        WithArguments() { }
    }
}
