//! tests: J01099 this-as-field-name
//! verdict: javac 27.0.1.1 reject h=987cb6f111ff37ac compiler.err.this.as.identifier@4:12
class Fields {
    Object this;
//         ^^^^ J01099 this-as-field-name
}
