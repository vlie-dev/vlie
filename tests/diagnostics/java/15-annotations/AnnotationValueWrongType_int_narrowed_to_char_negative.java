//! tests: J15004 int-constant-narrowed-to-char
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1515ce25cfc6b455
@interface Narrow {
    char c();
    char[] cs();
    byte b();
    short s();
    byte fromChar();
}

@Narrow(c = 0, cs = { 0, 65535 }, b = 127, s = 32767, fromChar = 'a')
class NarrowedConstants {}
