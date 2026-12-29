//! verdict: javac 27.0.1.1 reject h=54a11bf7f4e68246 compiler.err.except.never.thrown.in.try@2:30
class T { void f() { try { } catch (java.io.IOException e) {} } }
//~^ J23003 jdk-catch-type-never-thrown
