//! verdict: javac 27.0.1.1 reject h=13aec8f97bd9c592 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@2:26
class C<E> { void f() { E.staticMethod(); } }
                     // ^ J09001
