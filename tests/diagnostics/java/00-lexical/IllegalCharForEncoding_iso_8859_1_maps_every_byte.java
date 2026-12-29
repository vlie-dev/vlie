//! tests: J00033 iso-8859-1-maps-every-byte
//! options: -encoding ISO-8859-1
//! expect: none
//! verdict: javac 25.0.5 accept h=f0f193976a876ce9
class IllegalCharForEncodingLatin1 {
    String s = "aÿb";
    // café
}
