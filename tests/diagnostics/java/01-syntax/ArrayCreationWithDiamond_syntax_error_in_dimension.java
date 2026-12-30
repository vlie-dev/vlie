//! tests: J01080 syntax-error-in-dimension
//! verdict: javac 27.0.1.1 reject h=b080f668847941d5 compiler.err.generic.array.creation@7:20 compiler.err.illegal.start.of.expr@7:50
// javac checks the diamond once it has read the dimensions, so the syntax
// error inside them hides the check.
class Arrays {
    void m() {
        Object a = new java.util.ArrayList<>[2 + ];
//~^ J01008
//                 ^ J09006
    }
}
