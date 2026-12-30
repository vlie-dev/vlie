//! tests: J32005 before-close-with-later-declaration
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=a9e7ac2751267eed compiler.warn.dangling.doc.comment@6:5 compiler.warn.dangling.doc.comment@8:5 compiler.warn.dangling.doc.comment@11:15
class Docs {
    void m() {}
    /** end of body */
    //~^ J32005 before-close-with-later-declaration
    /** stray */ ;
    //~^ J32005 before-close-with-later-declaration
    enum F {
        A, B, /** after comma */
        //~^ J32005 before-close-with-later-declaration
    }
}
class Later {}
