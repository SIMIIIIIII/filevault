package tcp

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"io"
	"net"
	"testing"
	"time"

	"github.com/SIMIIIII/api-gateway/filevault"
	"google.golang.org/protobuf/proto"
)

func readRequestFrame(conn net.Conn) (filevault.RequestListTcp, []byte, error) {
	var requestType [1]byte
	if _, err := io.ReadFull(conn, requestType[:]); err != nil {
		return 0, nil, err
	}

	var header [4]byte
	if _, err := io.ReadFull(conn, header[:]); err != nil {
		return 0, nil, err
	}
	payload := make([]byte, binary.BigEndian.Uint32(header[:]))
	if _, err := io.ReadFull(conn, payload); err != nil {
		return 0, nil, err
	}

	return filevault.RequestListTcp(requestType[0]), payload, nil
}

func writeResponseFrame(conn net.Conn, message proto.Message) error {
	payload, err := proto.Marshal(message)
	if err != nil {
		return err
	}

	var header [8]byte
	binary.BigEndian.PutUint64(header[:], uint64(len(payload)))
	if err := writeAll(conn, header[:]); err != nil {
		return err
	}
	return writeAll(conn, payload)
}

func TestUploadUsesRawDataAndDigest(t *testing.T) {
	clientConn, serverConn := net.Pipe()
	defer clientConn.Close()
	defer serverConn.Close()
	_ = clientConn.SetDeadline(time.Now().Add(2 * time.Second))
	_ = serverConn.SetDeadline(time.Now().Add(2 * time.Second))

	client := &ClientFileVaultTcp{conn: clientConn, maxResponseSize: 1024}
	data := []byte("upload payload")
	digest := sha256.Sum256(data)
	serverErr := make(chan error, 1)

	go func() {
		requestType, payload, err := readRequestFrame(serverConn)
		if err != nil {
			serverErr <- err
			return
		}
		if requestType != filevault.RequestListTcp_UPLOAD {
			serverErr <- io.ErrUnexpectedEOF
			return
		}

		metadata := &filevault.UploadMetadata{}
		if err := proto.Unmarshal(payload, metadata); err != nil {
			serverErr <- err
			return
		}
		if metadata.Size != int64(len(data)) {
			serverErr <- io.ErrUnexpectedEOF
			return
		}

		uploaded := make([]byte, len(data))
		if _, err := io.ReadFull(serverConn, uploaded); err != nil {
			serverErr <- err
			return
		}
		var receivedDigest [sha256.Size]byte
		if _, err := io.ReadFull(serverConn, receivedDigest[:]); err != nil {
			serverErr <- err
			return
		}
		if string(uploaded) != string(data) || receivedDigest != digest {
			serverErr <- io.ErrUnexpectedEOF
			return
		}

		if err := writeResponseFrame(serverConn, &filevault.RequestTypeResponse{Status: filevault.Status_DONE}); err != nil {
			serverErr <- err
			return
		}
		serverErr <- writeResponseFrame(serverConn, &filevault.UploadResponse{
			Status: filevault.Status_DONE,
			Sha256: hex.EncodeToString(digest[:]),
		})
	}()

	if _, err := client.Upload(t.Context(), "test.bin", bytes.NewReader(data), int64(len(data))); err != nil {
		t.Fatalf("Upload() error = %v", err)
	}
	if err := <-serverErr; err != nil {
		t.Fatalf("server-side protocol check failed: %v", err)
	}
}

func TestDownloadReadsMetadataPayloadDigestAndCompletion(t *testing.T) {
	clientConn, serverConn := net.Pipe()
	defer clientConn.Close()
	defer serverConn.Close()
	_ = clientConn.SetDeadline(time.Now().Add(2 * time.Second))
	_ = serverConn.SetDeadline(time.Now().Add(2 * time.Second))

	client := &ClientFileVaultTcp{conn: clientConn, maxResponseSize: 1024}
	data := []byte("download payload")
	digest := sha256.Sum256(data)
	serverErr := make(chan error, 1)

	go func() {
		requestType, _, err := readRequestFrame(serverConn)
		if err != nil {
			serverErr <- err
			return
		}
		if requestType != filevault.RequestListTcp_DOWNLOAD {
			serverErr <- io.ErrUnexpectedEOF
			return
		}
		if err := writeResponseFrame(serverConn, &filevault.RequestTypeResponse{Status: filevault.Status_DONE}); err != nil {
			serverErr <- err
			return
		}
		if err := writeResponseFrame(serverConn, &filevault.DownloadResponse{
			Status: filevault.Status_IN_PROGRESS,
			Metadata: &filevault.UploadMetadata{
				Size:   int64(len(data)),
				Sha256: hex.EncodeToString(digest[:]),
			},
		}); err != nil {
			serverErr <- err
			return
		}
		if err := writeAll(serverConn, data); err != nil {
			serverErr <- err
			return
		}
		if err := writeAll(serverConn, digest[:]); err != nil {
			serverErr <- err
			return
		}
		serverErr <- writeResponseFrame(serverConn, &filevault.DownloadResponse{Status: filevault.Status_DONE})
	}()

	var downloaded bytes.Buffer
	if err := client.Download(t.Context(), 42, &downloaded); err != nil {
		t.Fatalf("Download() error = %v", err)
	}
	if downloaded.String() != string(data) {
		t.Fatalf("Download() = %q, want %q", downloaded.String(), data)
	}
	if err := <-serverErr; err != nil {
		t.Fatalf("server-side protocol check failed: %v", err)
	}
}

func TestLoginWithTokenSendsStoredToken(t *testing.T) {
	clientConn, serverConn := net.Pipe()
	defer clientConn.Close()
	defer serverConn.Close()
	_ = clientConn.SetDeadline(time.Now().Add(2 * time.Second))
	_ = serverConn.SetDeadline(time.Now().Add(2 * time.Second))

	client := &ClientFileVaultTcp{
		conn:            clientConn,
		maxResponseSize: 1024,
		token:           "existing-token",
	}
	serverErr := make(chan error, 1)

	go func() {
		requestType, payload, err := readRequestFrame(serverConn)
		if err != nil {
			serverErr <- err
			return
		}
		if requestType != filevault.RequestListTcp_LOGIN_WITH_TOKEN {
			serverErr <- io.ErrUnexpectedEOF
			return
		}

		request := &filevault.LogWithTokenRequest{}
		if err := proto.Unmarshal(payload, request); err != nil {
			serverErr <- err
			return
		}
		if request.Token != "existing-token" {
			serverErr <- io.ErrUnexpectedEOF
			return
		}
		if err := writeResponseFrame(serverConn, &filevault.RequestTypeResponse{Status: filevault.Status_DONE}); err != nil {
			serverErr <- err
			return
		}
		serverErr <- writeResponseFrame(serverConn, &filevault.LoginResponse{
			Status: filevault.Status_DONE,
			Token:  "existing-token",
		})
	}()

	token, err := client.LoginWithToken(t.Context())
	if err != nil {
		t.Fatalf("LoginWithToken() error = %v", err)
	}
	if token != "existing-token" {
		t.Fatalf("LoginWithToken() = %q, want %q", token, "existing-token")
	}
	if err := <-serverErr; err != nil {
		t.Fatalf("server-side protocol check failed: %v", err)
	}
}
