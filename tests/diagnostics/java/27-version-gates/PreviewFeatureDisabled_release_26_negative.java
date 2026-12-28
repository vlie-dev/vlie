//! release: 26
//! preview: true
//! expect: none
//! tests: J27011 primitive-pattern-preview-enabled-release-26
//! verdict: javac 26.0.2.1 accept h=85d978f1238b2abc
class T { boolean f(Object o) { return o instanceof int i; } }
