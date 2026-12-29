//! verdict: javac 27.0.1.1 reject h=9cf7297a4efb8806 compiler.err.statement.not.expected@2:13
class Foo { return; }
         // ^^^^^^ J01027 statement-in-class-body
