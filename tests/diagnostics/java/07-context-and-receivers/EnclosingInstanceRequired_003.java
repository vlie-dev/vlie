//! verdict: javac 27.0.1.1 reject h=5749df314652107c compiler.err.non-static.cant.be.ref(-,kindname.variable)@2:48
class Graph { class Node {} static Node ROOT = new Node(); }
                                            // ^^^^^^^^^^ J07002 new-inner-in-static-field-initializer
