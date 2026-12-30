//! tests: J13012 shadowed-override-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8ef2246991fdff6e
class Separated {
    @Override
    public boolean nodeHasJoinedClusterOnce() {
        return true;
    }

    @Override
    public void publish() {}

    @interface Override {}
}
