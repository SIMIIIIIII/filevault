package tcp

import (
	"context"
	"crypto/sha256"
	"crypto/tls"
	"encoding/hex"
	"fmt"
	"io"
	"net"
	"time"

	"github.com/SIMIIIII/api-gateway/filevault"
	"github.com/SIMIIIII/api-gateway/internal/tlsconf"
	"google.golang.org/protobuf/proto"
)

type ClientFileVaultTcp struct {
	token           string
	conn            net.Conn
	maxResponseSize uint64
}

func Connect(ctx context.Context, addr string, opts tlsconf.Options) (*ClientFileVaultTcp, error) {
	tlsConfig, err := opts.Config()
	if err != nil {
		return nil, err
	}

	dialer := &tls.Dialer{Config: tlsConfig}
	conn, err := dialer.DialContext(ctx, "tcp", addr)
	if err != nil {
		return nil, fmt.Errorf("connexion TLS: %w", err)
	}

	return &ClientFileVaultTcp{conn: conn, maxResponseSize: 100 * 1024 * 1024}, nil
}

func (client *ClientFileVaultTcp) Close() error {
	return client.conn.Close()
}

func (client *ClientFileVaultTcp) bindContext(ctx context.Context) func() {
	if deadline, ok := ctx.Deadline(); ok {
		_ = client.conn.SetDeadline(deadline)
	}
	done := make(chan struct{})
	exited := make(chan struct{})
	go func() {
		defer close(exited)
		select {
		case <-ctx.Done():
			_ = client.conn.SetDeadline(time.Unix(1, 0))
		case <-done:
		}
	}()
	return func() {
		close(done)
		<-exited
		if ctx.Err() == nil {
			_ = client.conn.SetDeadline(time.Time{})
		}
	}
}

func (client *ClientFileVaultTcp) sendRequest(payload []byte, request filevault.RequestListTcp) error {
	if err := send(client.conn, payload, request); err != nil {
		return err
	}

	return client.receiveRequestStatus()
}

func (client *ClientFileVaultTcp) receiveRequestStatus() error {
	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return err
	}

	response := &filevault.RequestTypeResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return fmt.Errorf("décoder le statut de la requête : %w", err)
	}
	if response.Status != filevault.Status_DONE {
		return fmt.Errorf("requête refusée par le serveur : %s", response.Message)
	}

	return nil
}

// GetToken returns the stored authentication token
func (client *ClientFileVaultTcp) GetToken() (string, error) {
	if client.token == "" {
		return "", fmt.Errorf("no token stored - please login first")
	}
	return client.token, nil
}

func (client *ClientFileVaultTcp) SetToken(token string) {
	client.token = token
}

func (client *ClientFileVaultTcp) InvalidateToken() error {
	client.token = ""
	return nil
}

func (client *ClientFileVaultTcp) List(ctx context.Context,
	page int32,
	limit int32) (*filevault.ListResponse, error) {
	defer client.bindContext(ctx)()

	request := &filevault.ListRequest{Page: page, Limit: limit}

	payload, err := proto.Marshal(request)
	if err != nil {
		return nil, fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_LIST); err != nil {
		return nil, err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return nil, err
	}

	response := &filevault.ListResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return nil, fmt.Errorf("décoder la réponse : %w", err)
	}
	if response.Status != filevault.Status_DONE {
		return nil, fmt.Errorf("erreur lors de la récupération des fichiers : %s", response.Message)
	}
	return response, nil
}

func (client *ClientFileVaultTcp) Healthy(ctx context.Context) (string, error) {
	defer client.bindContext(ctx)()

	request := &filevault.HealthyRequest{}

	payload, err := proto.Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_HEALTHY); err != nil {
		return "", err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return "", err
	}

	response := &filevault.HealthyResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return "", fmt.Errorf("décoder la réponse : %w", err)
	}
	if response.Status != filevault.Status_DONE {
		return "", fmt.Errorf("erreur de santé du serveur : %s", response.Message)
	}

	return response.Message, nil
}

func (client *ClientFileVaultTcp) Login(ctx context.Context, email string, password string) (string, error) {
	defer client.bindContext(ctx)()

	request := &filevault.LoginRequest{Email: email, Password: password}

	payload, err := proto.Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_LOGIN); err != nil {
		return "", err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return "", err
	}

	response := &filevault.LoginResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return "", fmt.Errorf("décoder la réponse : %w", err)
	}
	if response.Status != filevault.Status_DONE {
		return "", fmt.Errorf("échec de connexion : %s", response.Message)
	}

	client.token = response.Token

	return client.token, nil
}

func (client *ClientFileVaultTcp) LoginWithToken(ctx context.Context) (string, error) {
	defer client.bindContext(ctx)()

	if client.token == "" {
		return "", fmt.Errorf("no token stored - please log in first")
	}

	request := &filevault.LogWithTokenRequest{Token: client.token}
	payload, err := proto.Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_LOGIN_WITH_TOKEN); err != nil {
		return "", err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return "", err
	}

	response := &filevault.LoginResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return "", fmt.Errorf("décoder la réponse : %w", err)
	}
	if response.Status != filevault.Status_DONE {
		return "", fmt.Errorf("échec de connexion avec le token : %s", response.Message)
	}

	client.token = response.Token
	return client.token, nil
}

// Register creates a new user account
func (client *ClientFileVaultTcp) Register(
	ctx context.Context,
	username string,
	fullname string,
	email string,
	password string) (string, error) {
	defer client.bindContext(ctx)()

	request := &filevault.RegisterRequest{Username: username, Fullname: fullname, Email: email, Password: password}

	payload, err := proto.Marshal(request)
	if err != nil {
		return "", fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_REGISTER); err != nil {
		return "", err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return "", err
	}

	response := &filevault.RegisterResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return "", fmt.Errorf("décoder la réponse : %w", err)
	}

	if response.Status != filevault.Status_DONE {
		return "", fmt.Errorf("échec de l'inscription : %s", response.Message)
	}

	client.token = response.Token
	return response.Token, nil
}

// Delete removes a file from the server
func (client *ClientFileVaultTcp) Delete(ctx context.Context, fileID int64) error {
	defer client.bindContext(ctx)()

	request := &filevault.DeleteRequest{Id: fileID}

	payload, err := proto.Marshal(request)
	if err != nil {
		return fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_DELETE); err != nil {
		return err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return err
	}

	response := &filevault.DeleteResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return fmt.Errorf("décoder la réponse : %w", err)
	}

	if response.Status != filevault.Status_DONE {
		return fmt.Errorf("échec de la suppression : %s", response.Message)
	}
	return nil
}

func (client *ClientFileVaultTcp) Upload(
	ctx context.Context,
	nom string,
	r io.Reader,
	size int64) (*filevault.UploadResponse, error) {
	defer client.bindContext(ctx)()

	if size < 0 || uint64(size) > client.maxResponseSize {
		return nil, fmt.Errorf("File too long")
	}

	request := &filevault.UploadMetadata{Name: nom, Size: size}
	payload, err := proto.Marshal(request)
	if err != nil {
		return nil, fmt.Errorf("encoder la requête: %w", err)
	}

	if err := send(client.conn, payload, filevault.RequestListTcp_UPLOAD); err != nil {
		return nil, err
	}

	hasher := sha256.New()
	n, err := io.Copy(io.MultiWriter(client.conn, hasher), io.LimitReader(r, size+1))
	if err == nil && n != size {
		err = fmt.Errorf("l'entrée fait %d octets au lieu des %d annoncés", n, size)
	}
	if err != nil {
		// The stream is out of sync with the server; the connection cannot be reused.
		_ = client.conn.Close()
		return nil, err
	}
	if err := writeAll(client.conn, hasher.Sum(nil)); err != nil {
		return nil, err
	}
	if err := client.receiveRequestStatus(); err != nil {
		return nil, err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return nil, err
	}

	response := &filevault.UploadResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return nil, fmt.Errorf("décoder la réponse : %w", err)
	}

	if response.Status != filevault.Status_DONE {
		return nil, fmt.Errorf("échec de l'envoi : %s", response.Message)
	}

	return response, nil
}

func (client *ClientFileVaultTcp) Download(ctx context.Context, fileID int64, w io.Writer) error {
	defer client.bindContext(ctx)()

	request := &filevault.DownloadRequest{FileId: fileID}
	payload, err := proto.Marshal(request)
	if err != nil {
		return fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_DOWNLOAD); err != nil {
		return err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return err
	}

	response := &filevault.DownloadResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return fmt.Errorf("décoder la réponse : %w", err)
	}

	if response.Status != filevault.Status_IN_PROGRESS {
		return fmt.Errorf("échec du téléchargement : %s", response.Message)
	}
	if response.Metadata == nil {
		return fmt.Errorf("métadonnées de téléchargement manquantes")
	}
	if response.Metadata.Size < 0 || uint64(response.Metadata.Size) > client.maxResponseSize {
		return fmt.Errorf("File too long")
	}

	hasher := tlsconf.NewHasher()
	if _, err := io.CopyN(hasher.Writer(w), client.conn, response.Metadata.Size); err != nil {
		return fmt.Errorf("lire les données du téléchargement : %w", err)
	}

	var receivedHash [sha256.Size]byte
	if _, err := io.ReadFull(client.conn, receivedHash[:]); err != nil {
		return fmt.Errorf("lire le hash du téléchargement : %w", err)
	}
	if hex.EncodeToString(receivedHash[:]) != hasher.Hex() {
		return fmt.Errorf("hash du téléchargement incorrect")
	}
	if err := hasher.Verify(response.Metadata.Sha256); err != nil {
		return err
	}

	payloadResponse, err = received(client.conn, client.maxResponseSize)
	if err != nil {
		return err
	}
	completion := &filevault.DownloadResponse{}
	if err := proto.Unmarshal(payloadResponse, completion); err != nil {
		return fmt.Errorf("décoder la fin du téléchargement : %w", err)
	}
	if completion.Status != filevault.Status_DONE {
		return fmt.Errorf("échec du téléchargement : %s", completion.Message)
	}

	return nil
}
