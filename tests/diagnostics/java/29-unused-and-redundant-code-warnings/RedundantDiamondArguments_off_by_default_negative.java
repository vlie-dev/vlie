//! tests: J29003 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fdca64da9262bfb0
class Lists<X> {
    Lists<String> field = new Lists<String>();
}
