class LocalVarDecl {
    int typed() { int x = 42; int y = x + 1; return y; }
    int inferred() { var x = 42; var y = x + 1; return y; }
}
