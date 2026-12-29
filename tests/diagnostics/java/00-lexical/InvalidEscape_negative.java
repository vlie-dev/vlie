//! tests: J00006 octal-escape-ends-at-non-octal-digit
//! tests: J00006 lone-surrogate-unicode-escape
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e1e7a341176b8736
class A {
    String zero8 = "\08";
    String seven8 = "\78";
    String six8 = "\68";
    String fourDigits = "\477";
    String high = "\uD800";
    String low = "\uDFFF";
    char lone = '\uD800';
}
