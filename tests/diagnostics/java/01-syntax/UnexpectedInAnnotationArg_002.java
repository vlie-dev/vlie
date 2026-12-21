//! verdict: javac 25.0.5 reject h=87ebc54d1519daaa compiler.err.cant.resolve(-,kindname.class)@2:2 compiler.err.illegal.start.of.expr@2:6 compiler.err.illegal.start.of.expr@2:8
@Foo(>>) class Bar { }
  // ^^ J01035 operator-as-element-value
//~^^ J06007 unresolved-annotation-type
