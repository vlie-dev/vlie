class A { void f() { items.stream().toList();
items.stream().filter(candidate -> candidate.isVisible()).map(candidate -> candidate.withDefaultName()).sorted().toList(); } }
class B { void f() { return repositoryOfAllTheCandidates.filter(candidate -> candidate.isVisibleToTheCurrentUserOfTheRunningApplication()); } }
