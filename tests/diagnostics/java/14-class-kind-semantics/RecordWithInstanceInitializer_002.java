//! verdict: javac 27.0.1.1 reject h=7382dc81642ac2fa compiler.err.instance.initializer.not.allowed.in.records@2:28 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@2:30
record Box(int w, int h) { { validate(); } }
                        // ^ J14005
//~^^ J06005
