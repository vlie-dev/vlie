//! tests: J15010 annotation-interface-without-type-parameters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=abb37097227d26cf
@interface Tagged {
    Class<?> value();
}
