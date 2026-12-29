//! verdict: javac 27.0.1.1 reject h=dec57eff323b3fd0 compiler.err.except.never.thrown.in.try@2:56
class T { int f(String s) { try { return s.length(); } catch (java.io.IOException e) { return 0; } } }
//~^ J23003 jdk-method-throws-nothing
