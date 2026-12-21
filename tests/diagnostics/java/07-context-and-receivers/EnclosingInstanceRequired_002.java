//! verdict: javac 25.0.5 reject h=00262ee21dfc2bab compiler.err.non-static.cant.be.ref(-,kindname.variable)@2:56
class Box { class Cell {} static Cell build() { return new Cell(); } }
                                                    // ^^^^^^^^^^ J07002 new-inner-in-static-method
