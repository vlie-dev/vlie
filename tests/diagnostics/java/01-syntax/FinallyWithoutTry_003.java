//! verdict: javac 25.0.5 reject h=17f654f951049965 compiler.err.finally.without.try@2:26 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@2:36
class Foo { void baz() { finally { cleanup(); } } }
                      // ^^^^^^^ J01070 finally-as-statement
//~^^ J06005
