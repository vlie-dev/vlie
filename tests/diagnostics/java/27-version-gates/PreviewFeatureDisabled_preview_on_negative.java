//! tests: J27011 preview-enabled-at-latest-release
//! expect: none
//! preview: true
//! verdict: javac 27.0.1.1 accept h=365b203026e27862
class T { boolean f(Object o) { return o instanceof int i; } }
