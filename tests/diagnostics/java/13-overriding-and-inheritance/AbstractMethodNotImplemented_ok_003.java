//! tests: J13008 object-method-redeclared
//! expect: none
//! verdict: javac 27.0.1.1 accept h=12263ef8888544f4
interface I { String toString(); String toString(String arg); boolean equals(Object o); int hashCode(); } class C implements I { public String toString(String arg) { return arg; } }
