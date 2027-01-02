//! verdict: javac 27.0.1.1 reject h=ee465fd705db8ede compiler.err.limit.dimensions@4:1 compiler.err.limit.dimensions@4:16 compiler.err.limit.dimensions@4:529 compiler.err.limit.dimensions@8:5
// A compact canonical constructor receives the components as its
// generated parameters. Its descriptor and body both check their types.
record Deep(int[][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][] value) {
//~^ J08033 compact-record-field
//~^^ J08033 compact-record-implicit-accessor
//~^^^ J08033 compact-record-generated-parameter
    Deep {}
//~^ J08033 compact-record-descriptor
}
