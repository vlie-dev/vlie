//! tests: J01001 next-token-on-a-later-line
//! verdict: javac 27.0.1.1 reject h=de480526abb797ee compiler.err.expected@4:18
class Checks {
    int value = 1
    //~^ J01001 next-token-on-a-later-line

    int other = 2;
}
