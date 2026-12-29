//! tests: J15001 own-type-as-type-argument
//! expect: none
//! verdict: javac 25.0.5 accept h=cad0099d85198258
@interface Marker {
    Class<? extends Marker> value();
}
