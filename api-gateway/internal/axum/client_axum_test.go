package axum

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/SIMIIIII/api-gateway/filevault"
)

func TestUploadSendsMultipartFile(t *testing.T) {
	for _, data := range [][]byte{[]byte("file contents\x00"), {}} {
		t.Run(string(data), func(t *testing.T) {
			server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if r.Method != http.MethodPost || r.URL.Path != "/" {
					t.Errorf("request = %s %s, want POST /", r.Method, r.URL.Path)
				}
				if got := r.Header.Get("Authorization"); got != "Bearer test-token" {
					t.Errorf("Authorization = %q", got)
				}
				reader, err := r.MultipartReader()
				if err != nil {
					t.Errorf("multipart request: %v", err)
					http.Error(w, "invalid multipart request", http.StatusBadRequest)
					return
				}
				part, err := reader.NextPart()
				if err != nil {
					t.Errorf("read multipart part: %v", err)
					http.Error(w, "missing file", http.StatusBadRequest)
					return
				}
				if part.FormName() != "file" || part.FileName() != "example.txt" {
					t.Errorf("part = %q, filename = %q", part.FormName(), part.FileName())
				}
				got, err := io.ReadAll(part)
				if err != nil || !bytes.Equal(got, data) {
					t.Errorf("file data = %q, error = %v", got, err)
				}
				if _, err := reader.NextPart(); err != io.EOF {
					t.Errorf("expected one part, got %v", err)
				}
				w.Header().Set("Content-Type", "application/json")
				w.WriteHeader(http.StatusCreated)
				_, _ = io.WriteString(w, `{"id":42,"status":2,"name":"example.txt"}`)
			}))
			defer server.Close()

			client := ClientFileVaultAxum{
				token:           "test-token",
				conn:            *server.Client(),
				addres:          server.URL + "/",
				maxResponseSize: 1024,
			}
			result, err := client.Upload(context.Background(), "/tmp/example.txt", bytes.NewReader(data), int64(len(data)))
			if err != nil {
				t.Fatal(err)
			}
			if result.Id != 42 || result.Status != filevault.Status_DONE || result.Name != "example.txt" {
				t.Errorf("unexpected response: %v", result)
			}
		})
	}
}

func TestUploadReportsHTTPError(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "bad request", http.StatusBadRequest)
	}))
	defer server.Close()

	client := ClientFileVaultAxum{
		token:           "test-token",
		conn:            *server.Client(),
		addres:          server.URL + "/",
		maxResponseSize: 1024,
	}
	_, err := client.Upload(context.Background(), "example.txt", strings.NewReader("data"), 4)
	if err == nil || !strings.Contains(err.Error(), "400 Bad Request") {
		t.Fatalf("expected HTTP error, got %v", err)
	}
}

func TestHealthyCallsPublicHealthEndpoint(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.URL.Path != "/health" {
			t.Errorf("request = %s %s, want GET /health", r.Method, r.URL.Path)
		}
		if got := r.Header.Get("Authorization"); got != "" {
			t.Errorf("Authorization = %q, want no authorization header", got)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = io.WriteString(w, `{"message":"Server healthy","status":2}`)
	}))
	defer server.Close()

	client := ClientFileVaultAxum{
		conn:            *server.Client(),
		addres:          server.URL + "/",
		maxResponseSize: 1024,
	}
	message, err := client.Healthy(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if message != "Server healthy" {
		t.Fatalf("Healthy() = %q, want %q", message, "Server healthy")
	}
}

func TestDownloadVerifiesContentSHA256Header(t *testing.T) {
	data := []byte("hello world")
	sum := sha256.Sum256(data)

	for name, tc := range map[string]struct {
		header  string
		wantErr bool
	}{
		"valid":   {header: hex.EncodeToString(sum[:])},
		"wrong":   {header: hex.EncodeToString(make([]byte, 32)), wantErr: true},
		"missing": {header: "", wantErr: true},
	} {
		t.Run(name, func(t *testing.T) {
			server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if tc.header != "" {
					w.Header().Set("X-Content-SHA256", tc.header)
				}
				_, _ = w.Write(data)
			}))
			defer server.Close()

			client := ClientFileVaultAxum{
				token:           "test-token",
				conn:            *server.Client(),
				addres:          server.URL + "/",
				maxResponseSize: 1024,
			}
			var out bytes.Buffer
			err := client.Download(context.Background(), 1, &out)
			if (err != nil) != tc.wantErr {
				t.Fatalf("Download() error = %v, wantErr %v", err, tc.wantErr)
			}
		})
	}
}
