//! verdict: javac 27.0.1.1 reject h=642f38e2fb004176 compiler.err.cant.resolve(-,kindname.class)@2:2 compiler.err.expected@2:9
@Foo(123 abc) class Bar { }
      // ^^^ J01035 name-after-element-value
//~^^ J06007 unresolved-annotation-type
