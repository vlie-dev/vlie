//! tests: J14026 non-canonical-constructor-delegates
//! expect: none
//! verdict: javac 27.0.1.1 accept h=267ec2a519084889
record Point(int x, int y) {
    public Point(int x) {
        this(x, 0);
    }

    public Point(String text) {
        this(Integer.parseInt(text));
    }
}
