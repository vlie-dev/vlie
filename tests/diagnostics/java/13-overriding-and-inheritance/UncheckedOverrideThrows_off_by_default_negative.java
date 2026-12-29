//! tests: J13015 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a02c768a0902c422
class Base {
    <T extends Exception> void run() throws T {}
}

class Plain extends Base {
    @Override
    void run() throws Exception {}
}

class Generic<E extends Exception> {
    void run() throws E {}
}

class Raw extends Generic {
    @Override
    void run() throws Exception {}
}
