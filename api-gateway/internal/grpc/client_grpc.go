package grpc

import (
	"context"
	"fmt"
	"io"

	filevault "github.com/SIMIIIII/api-gateway/filevault"
	"github.com/SIMIIIII/api-gateway/internal/tlsconf"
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
func Connect(addr string, opts tlsconf.Options) (*ClientFileVaultGrcp, error) {
	tlsConfig, err := opts.Config()
	if err != nil {
		return nil, err
	}

	conn, err := grpc.NewClient(
		addr,
		grpc.WithTransportCredentials(credentials.NewTLS(tlsConfig)),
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

// Upload en client-streaming vers le serveur Rust; r doit fournir exactement size octets.
func (c *ClientFileVaultGrcp) Upload(
	ctx context.Context,
	nom string,
	r io.Reader,
	size int64) (*filevault.UploadResponse, error) {

	if size < 0 || uint64(size) > c.max_upload_bytes {
		return nil, fmt.Errorf("Data too long")
	}

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)

	stream, err := c.client.Upload(ctx)
	if err != nil {
		return nil, err
	}

	err = stream.Send(&filevault.UploadChunk{
		Payload: &filevault.UploadChunk_Metadata{
			Metadata: &filevault.UploadMetadata{Name: nom, Size: size},
		},
	})
	if err != nil {
		return nil, err
	}

	buf := make([]byte, 64*1024)
	var sent int64
	src := io.LimitReader(r, size+1)
	for {
		n, readErr := src.Read(buf)
		if n > 0 {
			sent += int64(n)
			if sent > size {
				return nil, fmt.Errorf("input is larger than the announced size %d", size)
			}
			if err := stream.Send(&filevault.UploadChunk{
				Payload: &filevault.UploadChunk_Data{Data: buf[:n]},
			}); err != nil {
				return nil, err
			}
		}
		if readErr == io.EOF {
			break
		}
		if readErr != nil {
			return nil, fmt.Errorf("read input: %w", readErr)
		}
	}
	if sent != size {
		return nil, fmt.Errorf("input is shorter than the announced size: %d of %d bytes", sent, size)
	}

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

func (c *ClientFileVaultGrcp) Download(ctx context.Context, fileID int64, w io.Writer) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	ctx = metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+c.token)

	stream, err := c.client.Download(ctx, &filevault.DownloadRequest{FileId: fileID})
	if err != nil {
		return err
	}

	first, err := stream.Recv()
	if err != nil {
		return err
	}
	header := first.GetHeader()
	if header == nil {
		return fmt.Errorf("first download message is not the metadata")
	}
	if header.Status == filevault.Status_FAILURE {
		return fmt.Errorf("download failed: %s", header.Message)
	}
	if header.Metadata == nil {
		return fmt.Errorf("download metadata missing")
	}
	if header.Metadata.Size < 0 || uint64(header.Metadata.Size) > c.max_upload_bytes {
		return fmt.Errorf("Data too long")
	}

	hasher := tlsconf.NewHasher()
	out := hasher.Writer(w)
	var total int64
	for {
		msg, err := stream.Recv()
		if err == io.EOF {
			break
		}
		if err != nil {
			return err
		}
		chunk := msg.GetChunk()
		if chunk == nil {
			return fmt.Errorf("unexpected download message")
		}

		total += int64(len(chunk.Data))
		if total > header.Metadata.Size {
			return fmt.Errorf("received more data than the announced size")
		}
		if _, err := out.Write(chunk.Data); err != nil {
			return fmt.Errorf("write output: %w", err)
		}
	}
	if total != header.Metadata.Size {
		return fmt.Errorf("incomplete download: %d of %d bytes", total, header.Metadata.Size)
	}

	return hasher.Verify(header.Metadata.Sha256)
}
