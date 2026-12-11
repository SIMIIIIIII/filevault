package tlsconf

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"hash"
	"io"
)

type Hasher struct{ h hash.Hash }

func NewHasher() *Hasher { return &Hasher{h: sha256.New()} }

func (s *Hasher) Writer(w io.Writer) io.Writer { return io.MultiWriter(w, s.h) }

func (s *Hasher) Hex() string { return hex.EncodeToString(s.h.Sum(nil)) }

func (s *Hasher) Verify(expected string) error {
	if expected == "" {
		return fmt.Errorf("server did not announce a SHA-256")
	}
	if got := s.Hex(); got != expected {
		return fmt.Errorf("SHA-256 mismatch: announced %s, computed %s", expected, got)
	}
	return nil
}
