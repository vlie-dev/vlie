//! verdict: javac 27.0.1.1 reject h=8437d0f5a2180f18 compiler.err.name.clash.same.erasure@2:57
class Box<T> {} class C { void f(Box<String> x) {} void f(Box<Integer> x) {} }
                                                     // ^ J13009 different-type-arguments
