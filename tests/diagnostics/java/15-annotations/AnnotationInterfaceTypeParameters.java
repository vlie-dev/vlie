//! verdict: javac 27.0.1.1 reject h=d75a0cacf4b629a1 compiler.err.intf.annotation.cant.have.type.params@2:19
@interface Tagged<T> {
//               ^ J15010 annotation-interface-with-a-type-parameter
    String value();
}
