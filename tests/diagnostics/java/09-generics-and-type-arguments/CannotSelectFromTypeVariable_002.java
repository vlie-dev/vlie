//! verdict: javac 25.0.5 reject h=05210e52d600646b compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:37
class C<T> { void f() { Object o = T.value; } }
                                // ^ J09001
