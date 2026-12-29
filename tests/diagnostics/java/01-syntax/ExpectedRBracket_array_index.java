//! verdict: javac 27.0.1.1 reject h=7c449e58c0e655fb compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:21 compiler.err.expected@2:26
class Foo { int x = arr[0; }
                      // ^ J01003 array-index
//~^^ J06004
