//! tests: J06007 module-import-in-supertype
//! expect: none
//! release: 25
//! verdict: javac 25.0.5 accept h=ca8b58ae7df8f11c
import module java.base;

class Words extends ArrayList<String> {}
