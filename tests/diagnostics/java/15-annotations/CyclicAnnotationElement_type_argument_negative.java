//! tests: J15001 own-type-as-type-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cad0099d85198258
@interface Marker {
    Class<? extends Marker> value();
}
