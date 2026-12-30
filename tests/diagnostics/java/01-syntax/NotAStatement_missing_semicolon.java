//! verdict: javac 27.0.1.1 reject h=7aaaa56db2eafeef compiler.err.not.stmt@2:24 compiler.err.expected@2:27
class A { void m() { 1 + 2 } }
//~^ J01073 missing-semicolon-is-a-second-fault
//~^^ J01001
