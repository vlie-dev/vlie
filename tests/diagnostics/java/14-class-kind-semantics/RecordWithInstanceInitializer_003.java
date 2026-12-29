//! verdict: javac 27.0.1.1 reject h=67d4d3d210845d93 compiler.err.instance.initializer.not.allowed.in.records@2:42 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@2:44
record Name(String first, String last) { { trim(); } }
                                      // ^ J14005
//~^^ J06005
