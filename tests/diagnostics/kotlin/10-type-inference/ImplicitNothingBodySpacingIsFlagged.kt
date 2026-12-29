//! verdict: kotlinc 2.4.20 reject h=9e6cc01b1f27a7ef IMPLICIT_NOTHING_RETURN_TYPE@3:5 IMPLICIT_NOTHING_RETURN_TYPE@4:5
//! varies: trivia before the expression body
fun compact()=TODO() //~ K10002 todo-body
fun spaced()   =error("x") //~ K10002 error-body
