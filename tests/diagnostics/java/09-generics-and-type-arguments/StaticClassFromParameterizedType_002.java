//! verdict: javac 27.0.1.1 reject h=74311650a1b077a1 compiler.err.cant.select.static.class.from.param.type@3:22
class Box<T> { interface I {} }
class C { Box<String>.I y; }
       // ^^^^^^^^^^^^^ J09002 member-interface
