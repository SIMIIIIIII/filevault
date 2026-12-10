package tcp

import (
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/hex"
	"fmt"
	"io"
	"net"
	"os"

	"github.com/SIMIIIII/api-gateway/filevault"
	"google.golang.org/protobuf/proto"
)

type ClientFileVaultTcp struct {
	token           string
	conn            net.Conn
	maxResponseSize uint64
}

func Connect(addr string, caFile string) (*ClientFileVaultTcp, error) {
	caPEM, err := os.ReadFile(caFile)
	if err != nil {
		return nil, fmt.Errorf("lire le certificat CA: %w", err)
	}

	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(caPEM) {
		return nil, fmt.Errorf("certificat CA invalide")
	}

	cert, err := tls.LoadX509KeyPair("../pki/client/client.crt", "../pki/client/client.key")
	if err != nil {
		return nil, fmt.Errorf("charger le certificat client: %w", err)
	}

	conn, err := tls.Dial("tcp", addr, &tls.Config{
		RootCAs:      roots,
		ServerName:   "localhost",
		Certificates: []tls.Certificate{cert},
	})

	if err != nil {
		return nil, fmt.Errorf("connexion TLS: %w", err)
	}

	return &ClientFileVaultTcp{conn: conn, maxResponseSize: 100 * 1024 * 1024}, nil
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
	data []byte) (*filevault.UploadResponse, error) {

	if len(data) > int(client.maxResponseSize) {
		return nil, fmt.Errorf("File too long")
	}

	shaByte := sha256.Sum256(data)
	sha := hex.EncodeToString(shaByte[:])
	size := len(data)
	request := &filevault.UploadMetadata{Name: nom, Size: int64(size), Sha256: sha}

	payload, err := proto.Marshal(request)
	if err != nil {
		return nil, fmt.Errorf("encoder la requête: %w", err)
	}

	if err := send(client.conn, payload, filevault.RequestListTcp_UPLOAD); err != nil {
		return nil, err
	}

	if err := writeAll(client.conn, data); err != nil {
		return nil, err
	}
	if err := writeAll(client.conn, shaByte[:]); err != nil {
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

// Download downloads a file from the server (server-streaming)
func (client *ClientFileVaultTcp) Download(ctx context.Context, fileID int64) ([]byte, error) {
	request := &filevault.DownloadRequest{FileId: fileID}
	payload, err := proto.Marshal(request)
	if err != nil {
		return nil, fmt.Errorf("encoder la requête: %w", err)
	}

	if err := client.sendRequest(payload, filevault.RequestListTcp_DOWNLOAD); err != nil {
		return nil, err
	}

	payloadResponse, err := received(client.conn, client.maxResponseSize)
	if err != nil {
		return nil, err
	}

	response := &filevault.DownloadResponse{}
	if err := proto.Unmarshal(payloadResponse, response); err != nil {
		return nil, fmt.Errorf("décoder la réponse : %w", err)
	}

	if response.Status != filevault.Status_IN_PROGRESS {
		return nil, fmt.Errorf("échec du téléchargement : %s", response.Message)
	}
	if response.Metadata == nil {
		return nil, fmt.Errorf("métadonnées de téléchargement manquantes")
	}
	if response.Metadata.Size < 0 || uint64(response.Metadata.Size) > client.maxResponseSize {
		return nil, fmt.Errorf("File too long")
	}

	data := make([]byte, int(response.Metadata.Size))
	if _, err := io.ReadFull(client.conn, data); err != nil {
		return nil, fmt.Errorf("lire les données du téléchargement : %w", err)
	}

	shaByte := sha256.Sum256(data)
	sha := hex.EncodeToString(shaByte[:])
	var receivedHash [sha256.Size]byte
	if _, err := io.ReadFull(client.conn, receivedHash[:]); err != nil {
		return nil, fmt.Errorf("lire le hash du téléchargement : %w", err)
	}
	if receivedHash != shaByte {
		return nil, fmt.Errorf("hash du téléchargement incorrect")
	}
	if sha != response.Metadata.Sha256 {
		return nil, fmt.Errorf("incorrect Sha256")
	}

	payloadResponse, err = received(client.conn, client.maxResponseSize)
	if err != nil {
		return nil, err
	}
	completion := &filevault.DownloadResponse{}
	if err := proto.Unmarshal(payloadResponse, completion); err != nil {
		return nil, fmt.Errorf("décoder la fin du téléchargement : %w", err)
	}
	if completion.Status != filevault.Status_DONE {
		return nil, fmt.Errorf("échec du téléchargement : %s", completion.Message)
	}

	return data, nil
}
