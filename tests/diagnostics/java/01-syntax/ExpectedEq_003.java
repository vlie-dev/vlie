//! verdict: javac 25.0.5 reject h=133c99bcb90c673b compiler.err.cant.resolve(-,kindname.class)@2:2 compiler.err.annotation.value.must.be.name.value@2:16 compiler.err.expected@2:17
@Mapped(p = 1, q 3) class Qux {}
             // ^ J01025 element-pair-without-equals
//~^^ J06007 unresolved-annotation-type
