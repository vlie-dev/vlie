//! tests: J00001 legal-token
//! tests: J00003 ascii-digit
//! tests: J00004 closed-literal
//! tests: J00005 closed-comment
//! tests: J00008 one-character
//! tests: J00009 escaped-line-feed
//! tests: J00010 bmp-character
//! tests: J00011 digits-after-prefix
//! tests: J00012 hex-digit-after-prefix
//! tests: J00013 exponent-with-digit
//! tests: J00015 binary-digits
//! tests: J00018 closed-text-block
//! tests: J00021 hex-float-with-exponent
//! tests: J00022 text-block-continuation
//! tests: J00024 unicode-escape
//! tests: J00027 four-hex-digits
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9b5a372c57e34d5c
class LexicalNearMisses {
    /* closed */ int x = 123 + 1;
    int binary = 0b01;
    int hex = 0xA;
    double decimal = 1e1;
    double hexFloat = 0x1.2p0;
    char single = 'a';
    char lineFeed = '\n';
    String closed = "\u0041";
    String block = """
        continued\
        line
        """;
}
