public record RecordMembers(int x, int y) {}
record Names(@Delegate @A.B java.util.List<String> names, int n) {}
record Person(@Nullable String nickname, @NonNull String name,
              @example.Nullable String[] unresolved,
              @javax.annotation.Nullable String @A ... aliases) {}
record Accessor(int x, int y) {
    public int x() { return Math.abs(x); }
}
record Canonical(int x, int y) {
    public Canonical(int x, int y) { this.x = x; this.y = y; }
}
record QualifiedOverload(a.Foo x) { QualifiedOverload(b.Foo x) { this.x = null; } }
record QualifiedCanonical(a.Foo x) { QualifiedCanonical(Foo x) { this.x = x; } }
record QualifiedNested(java.util.Map.Entry<String, String> e) {
    QualifiedNested(Map.Entry<String, String> e) { this.e = e; }
}
