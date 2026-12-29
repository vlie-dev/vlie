//! verdict: javac 27.0.1.1 reject h=8131ae9371f48c57 compiler.err.already.defined(-,kindname.variable)@4:12
class Fields {
    int size;
    String size;
//         ^ J05006 two-fields-of-one-name
}
