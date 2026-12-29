class T {
    static class TIFFTagSet {}

    void f() {
        TIFFTagSet
            empty[] = {},
            geo[]   = {  new TIFFTagSet() },
            exif[]  = { new TIFFTagSet() };
        int a[] = {1, 2}, b[] = {3}, c[][] = {{4}};
        char c0 = 'a';
        char c1[] = {c0}, c2[][] = {{c0}};
    }
}
