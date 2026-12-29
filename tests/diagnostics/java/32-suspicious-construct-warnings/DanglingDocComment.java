//! tests: J32005 earlier-doc-or-inside-header
//! xlint: dangling-doc-comments
//! verdict: javac 27.0.1.1 accept h=e6bbd1373779e225 compiler.warn.dangling.doc.comment@4:1 compiler.warn.dangling.doc.comment@8:1 compiler.warn.dangling.doc.comment@12:1 compiler.warn.dangling.doc.comment@16:17 compiler.warn.dangling.doc.comment@19:12 compiler.warn.dangling.doc.comment@21:12 compiler.warn.dangling.doc.comment@23:11 compiler.warn.dangling.doc.comment@27:9 compiler.warn.dangling.doc.comment@30:14 compiler.warn.dangling.doc.comment@33:9
/** before package */
//~^ J32005 earlier-doc-or-inside-header
package p;

/** before import */
//~^ J32005 earlier-doc-or-inside-header
import java.util.List;

/** one */
//~^ J32005 earlier-doc-or-inside-header
/** two */
class Docs {
    @Deprecated /** after annotation */
    //~^ J32005 earlier-doc-or-inside-header
    int g;
    public /** among modifiers */ void n() {}
    //~^ J32005 earlier-doc-or-inside-header
    void p(/** parameter */ int a) {}
    //~^ J32005 earlier-doc-or-inside-header
    int z /** initializer */ = 1;
    //~^ J32005 earlier-doc-or-inside-header
    enum E {
        /** c1 */ X,
        /** c2 */ /** c3 */ Y;
        //~^ J32005 earlier-doc-or-inside-header
    }
    record R(/** component */ int a) {}
    //~^ J32005 earlier-doc-or-inside-header
    Object o = new Object() {
        /** a */
        //~^ J32005 earlier-doc-or-inside-header
        /** b */
        void q() {}
    };
    List<String> l;
}
