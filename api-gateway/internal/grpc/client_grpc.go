package grpc

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"fmt"
	"io"
	"os"

	filevault "github.com/SIMIIIII/api-gateway/filevault"
	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/metadata"
)

type ClientFileVaultGrcp struct {
	conn             *grpc.ClientConn
	client           filevault.FileVaultClient
	token            string
	max_upload_bytes uint64
}

// Connexion avec mTLS vers le serveur Rust
func Connect(addr, caFile, certFile, keyFile string) (*ClientFileVaultGrcp, error) {
	caPEM, err := os.ReadFile(caFile)
	if err != nil {
		return nil, fmt.Errorf("lire le certificat CA: %w", err)
	}
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM(caPEM) {
		return nil, fmt.Errorf("certificat CA invalide")
	}

	cert, err := tls.LoadX509KeyPair(certFile, keyFile)
	if err != nil {
		return nil, fmt.Errorf("charger le certificat client: %w", err)
	}

	creds := credentials.NewTLS(&tls.Config{
		RootCAs:      roots,
		ServerName:   "localhost",
		Certificates: []tls.Certificate{cert},
	})

	conn, err := grpc.NewClient(
		addr,
		grpc.WithTransportCredentials(creds),
	)

	if err != nil {
		return nil, fmt.Errorf("connexion gRPC: %w", err)
	}

	return &ClientFileVaultGrcp{
		conn:             conn,
		client:           filevault.NewFileVaultClient(conn),
		max_upload_bytes: 100 * 1024 * 1024,
	}, nil
}

func (c *ClientFileVaultGrcp) Fermer() error {
	return c.conn.Close()
}

// GetToken returns the stored authentication token
func (c *ClientFileVaultGrcp) GetToken() (string, error) {
	if c.token == "" {
		return "", fmt.Errorf("no token stored - please login first")
	}
	return c.token, nil
}

func (client *ClientFileVaultGrcp) SetToken(token string) {
	client.token = token
}

func (c *ClientFileVaultGrcp) InvalidateToken() error {
	c.token = ""
	return nil
}

// connect au serveur
func (c *ClientFileVaultGrcp) Login(ctx context.Context, email string, password string) (string, error) {
	token, err := c.client.Login(ctx, &filevault.LoginRequest{
		Email:    email,
		Password: password,
	})

	if err != nil {
		return "", err
	}

	c.token = token.Token

	return c.token, nil
}

func (c *ClientFileVaultGrcp) Healthy(
	ctx context.Context) (string, error) {

	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)
	healthy, err := c.client.Healthy(ctx, &filevault.HealthyRequest{})

	if err != nil {
		return "", err
	}

	return healthy.Message, nil
}

func (c *ClientFileVaultGrcp) LoginWithToken(ctx context.Context) (string, error) {

	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)
	token, err := c.client.LogWithToken(ctx, &filevault.LogWithTokenRequest{Token: c.token})
	if err != nil {
		return "", err
	}
	return token.Token, nil
}

func (c *ClientFileVaultGrcp) List(
	ctx context.Context, page int32, limit int32) (*filevault.ListResponse, error) {
	// Add token to request metadata with Bearer format
	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)

	listFiles, err := c.client.List(ctx, &filevault.ListRequest{
		Page:  page,
		Limit: limit,
	})

	if err != nil {
		return &filevault.ListResponse{}, err
	}
	return listFiles, nil
}

// Upload en client-streaming vers le serveur Rust
func (c *ClientFileVaultGrcp) Upload(
	ctx context.Context,
	nom string,
	data []byte) (*filevault.UploadResponse, error) {

	if len(data) > int(c.max_upload_bytes) {
		return nil, fmt.Errorf("Data too long")
	}

	// Add token to request metadata with Bearer format
	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)

	stream, err := c.client.Upload(ctx)
	if err != nil {
		return nil, err
	}

	// 1. Envoyer les métadonnées
	err = stream.Send(&filevault.UploadChunk{
		Payload: &filevault.UploadChunk_Metadata{
			Metadata: &filevault.UploadMetadata{
				Name: nom,
				Size: int64(len(data)),
			},
		},
	})
	if err != nil {
		return nil, err
	}

	// 2. Envoyer les données par chunks de 64KB
	chunkSize := 64 * 1024
	for i := 0; i < len(data); i += chunkSize {
		end := i + chunkSize
		if end > len(data) {
			end = len(data)
		}
		err = stream.Send(&filevault.UploadChunk{
			Payload: &filevault.UploadChunk_Data{
				Data: data[i:end],
			},
		})
		if err != nil {
			return nil, err
		}
	}

	// 3. Fermer le stream et récupérer la réponse
	return stream.CloseAndRecv()
}

// Register creates a new user account
func (c *ClientFileVaultGrcp) Register(ctx context.Context, username string, fullname string, email string, password string) (string, error) {
	resp, err := c.client.Register(ctx, &filevault.RegisterRequest{
		Username: username,
		Fullname: fullname,
		Email:    email,
		Password: password,
	})

	if err != nil {
		return "", err
	}

	if resp.Status != 2 {
		return "", fmt.Errorf("registration failed with status: %d", resp.Status)
	}

	c.token = resp.Token

	return c.token, nil
}

// Delete removes a file from the server
func (c *ClientFileVaultGrcp) Delete(ctx context.Context, fileID int64) error {
	// Add token to request metadata with Bearer format
	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)

	resp, err := c.client.Delete(ctx, &filevault.DeleteRequest{
		Id: fileID,
	})

	if err != nil {
		return err
	}

	if resp.Status == filevault.Status_FAILURE {
		return fmt.Errorf("%s", resp.Message)
	}

	return nil
}

// Download downloads a file from the server (server-streaming)
func (c *ClientFileVaultGrcp) Download(ctx context.Context, fileID int64) ([]byte, error) {
	// Add token to request metadata with Bearer format
	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)

	stream, err := c.client.Download(ctx, &filevault.DownloadRequest{
		FileId: fileID,
	})

	if err != nil {
		return nil, err
	}

	var data []byte
	var total_size int

	for {
		chunk, err := stream.Recv()
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, err
		}

		total_size += len(chunk.Data)
		if total_size > int(c.max_upload_bytes) {
			return nil, fmt.Errorf("Data too long")
		}

		data = append(data, chunk.Data...)
	}

	return data, nil
}
