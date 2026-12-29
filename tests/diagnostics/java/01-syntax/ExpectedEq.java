//! verdict: javac 27.0.1.1 reject h=049822d9a2c5b5cb compiler.err.cant.resolve(-,kindname.class)@2:2 compiler.err.annotation.value.must.be.name.value@2:13 compiler.err.expected@2:14
@Foo(a = 1, b 2) class Bar {}
          // ^ J01025 element-pair-without-equals
//~^^ J06007 unresolved-annotation-type
