//! verdict: javac 25.0.5 reject h=ffa55f4dd66d7ed0 compiler.err.cant.resolve(-,kindname.class)@2:2 compiler.err.annotation.value.must.be.name.value@2:16 compiler.err.expected@2:17
@Config(x = 1, y 2) class Baz {}
             // ^ J01025 element-pair-without-equals
//~^^ J06007 unresolved-annotation-type
