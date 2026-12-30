//! verdict: javac 27.0.1.1 reject h=4df3589347bf2e6a compiler.err.override.weaker.access(compiler.misc.cant.override,-)@2:76
class Base { protected void h() {} } class Sub extends Base { private void h() {} }
                                                                        // ^ J13005 protected-to-private
