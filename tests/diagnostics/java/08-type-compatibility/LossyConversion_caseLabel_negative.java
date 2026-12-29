//! tests: J08002 case-label-fits-selector
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c5172d72fee9cd00
class L {
    static final int SMALL = 100;

    void f(byte b, char c, Integer boxed, short s, Byte bb, Short sb, Character cb) {
        switch (b) { case 'a': break; case SMALL: break; case -1: break; case SMALL + 27: break; }
        switch (c) { case 65535: break; }
        switch (boxed) { case 1: break; }
        switch (s) { case (byte) 3: break; case 30000: break; }
        switch (bb) { case 1: break; case 'a': break; }
        switch (sb) { case 'a': break; }
        switch (cb) { case 65: break; }
    }
}
