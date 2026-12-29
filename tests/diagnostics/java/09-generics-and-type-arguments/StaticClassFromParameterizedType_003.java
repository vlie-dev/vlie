//! verdict: javac 27.0.1.1 reject h=7d0cd5340dbadc64 compiler.err.cant.select.static.class.from.param.type@3:24
class Cont<T> { enum E { A } }
class C { Cont<Integer>.E e; }
       // ^^^^^^^^^^^^^^^ J09002 member-enum
