//! verdict: javac 25.0.5 reject h=ff3475b080d22ddc compiler.err.unreported.exception.need.to.catch.or.throw@2:45
class A { void f(java.io.Reader r) { r.close(); } }
//                                   ^^^^^^^^^ J23001 call-to-throwing-jdk-method
