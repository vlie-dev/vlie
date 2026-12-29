//! verdict: javac 27.0.1.1 reject h=737ea663d97d4ef2 compiler.err.except.never.thrown.in.try@2:44
class T { void f() { try { new Object(); } catch (java.io.IOException e) {} } }
//~^ J23003 jdk-constructor-throws-nothing
