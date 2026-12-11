package handlers

import "testing"

func TestShortHashDoesNotPanicOnShortValues(t *testing.T) {
	for in, want := range map[string]string{
		"":                     "",
		"abc":                  "abc",
		"0123456789abcdef0123": "0123456789abcdef...",
	} {
		if got := ShortHash(in); got != want {
			t.Errorf("ShortHash(%q) = %q, want %q", in, got, want)
		}
	}
}
