class FieldAccess {
    int x;
    int read_this() { return this.x; }
    int read_local(FieldAccess other) { return other.x; }
}
