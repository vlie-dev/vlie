//! verdict: javac 27.0.1.1 reject h=7eef541a463ffaf9 compiler.err.repeated.interface@2:62
interface Box<T> {} class A {} class D implements Box<A>, Box<A> {}
                                                          // ^^^ J13003 same-parameterization-twice
