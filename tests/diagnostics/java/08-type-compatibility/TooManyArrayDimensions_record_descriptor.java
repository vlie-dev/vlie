//! verdict: javac 27.0.1.1 reject h=e8c53299e47f76f3 compiler.err.limit.dimensions@4:1 compiler.err.limit.dimensions@4:529
// The implicit field, accessor and canonical constructor have the
// component's type. javac groups generated descriptor errors by position.
record Deep(int[][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][] value) {}
//~^ J08033 record-component-field
//~^^ J08033 implicit-record-descriptor
