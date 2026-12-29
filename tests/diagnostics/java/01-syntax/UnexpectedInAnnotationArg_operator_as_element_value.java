//! varies: operator as annotation element value
//! verdict: javac 27.0.1.1 reject h=87ebc54d1519daaa compiler.err.cant.resolve(-,kindname.class)@3:2 compiler.err.illegal.start.of.expr@3:6 compiler.err.illegal.start.of.expr@3:8
@Foo(>>) class Bar { }
  // ^^ J01035 operator-as-element-value
//~^^ J06007 unresolved-annotation-type
