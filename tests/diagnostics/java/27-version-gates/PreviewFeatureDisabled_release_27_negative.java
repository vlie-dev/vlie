//! release: 27
//! preview: true
//! expect: none
//! tests: J27011 primitive-pattern-preview-enabled-release-27
//! verdict: javac 27.0.1.1 accept h=9aed56e57afafd11
class T { boolean f(Object o) { return o instanceof int i; } }
