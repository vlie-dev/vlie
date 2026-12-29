//! tests: K00028 literal-dollar
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=316c2dd0e9d7a0f7
val name = "Kotlin"
val `1name` = "quoted"
val regex = "^ +$"
val text = "$. $1 $`"
val raw = """$. $"""
val extra = "$$name"
val quoted = "$`1name`"
