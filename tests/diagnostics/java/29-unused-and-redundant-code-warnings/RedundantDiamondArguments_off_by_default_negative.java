//! tests: J29003 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=fdca64da9262bfb0
class Lists<X> {
    Lists<String> field = new Lists<String>();
}
