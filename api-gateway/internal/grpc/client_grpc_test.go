package grpc

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/SIMIIIII/api-gateway/filevault"
	gogrpc "google.golang.org/grpc"
	"google.golang.org/grpc/credentials"
)

type loginServer struct {
	filevault.UnimplementedFileVaultServer
}

func (loginServer) Login(context.Context, *filevault.LoginRequest) (*filevault.LoginResponse, error) {
	return &filevault.LoginResponse{Token: "test-token"}, nil
}

func TestConnectMutualTLS(t *testing.T) {
	dir := t.TempDir()
	caKey, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	ca := &x509.Certificate{
		SerialNumber: big.NewInt(1), Subject: pkix.Name{CommonName: "test CA"},
		NotBefore: now.Add(-time.Hour), NotAfter: now.Add(time.Hour),
		IsCA: true, BasicConstraintsValid: true, KeyUsage: x509.KeyUsageCertSign,
	}
	caDER, err := x509.CreateCertificate(rand.Reader, ca, ca, &caKey.PublicKey, caKey)
	if err != nil {
		t.Fatal(err)
	}
	ca, err = x509.ParseCertificate(caDER)
	if err != nil {
		t.Fatal(err)
	}
	caPath := filepath.Join(dir, "ca.crt")
	if err := os.WriteFile(caPath, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: caDER}), 0600); err != nil {
		t.Fatal(err)
	}

	issue := func(name string, usage x509.ExtKeyUsage, dnsNames []string) (string, string) {
		t.Helper()
		key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
		if err != nil {
			t.Fatal(err)
		}
		template := &x509.Certificate{
			SerialNumber: big.NewInt(2), NotBefore: now.Add(-time.Hour), NotAfter: now.Add(time.Hour),
			KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{usage}, DNSNames: dnsNames,
		}
		der, err := x509.CreateCertificate(rand.Reader, template, ca, &key.PublicKey, caKey)
		if err != nil {
			t.Fatal(err)
		}
		keyDER, err := x509.MarshalPKCS8PrivateKey(key)
		if err != nil {
			t.Fatal(err)
		}
		certPath, keyPath := filepath.Join(dir, name+".crt"), filepath.Join(dir, name+".key")
		if err := os.WriteFile(certPath, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), 0600); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(keyPath, pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: keyDER}), 0600); err != nil {
			t.Fatal(err)
		}
		return certPath, keyPath
	}

	serverCertPath, serverKeyPath := issue("server", x509.ExtKeyUsageServerAuth, []string{"localhost"})
	clientCertPath, clientKeyPath := issue("client", x509.ExtKeyUsageClientAuth, nil)
	serverCert, err := tls.LoadX509KeyPair(serverCertPath, serverKeyPath)
	if err != nil {
		t.Fatal(err)
	}
	clientCAs := x509.NewCertPool()
	clientCAs.AddCert(ca)
	server := gogrpc.NewServer(gogrpc.Creds(credentials.NewTLS(&tls.Config{
		Certificates: []tls.Certificate{serverCert},
		ClientAuth:   tls.RequireAndVerifyClientCert,
		ClientCAs:    clientCAs,
	})))
	filevault.RegisterFileVaultServer(server, loginServer{})
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	go server.Serve(listener)
	t.Cleanup(server.Stop)

	client, err := Connect(listener.Addr().String(), caPath, clientCertPath, clientKeyPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { client.Fermer() })
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if _, err := client.Login(ctx, "user@example.test", "password"); err != nil {
		t.Fatalf("mTLS login failed: %v", err)
	}
	if token, err := client.GetToken(); err != nil || token != "test-token" {
		t.Fatalf("unexpected token %q: %v", token, err)
	}

	untrustedClient, err := Connect(listener.Addr().String(), clientCertPath, clientCertPath, clientKeyPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { untrustedClient.Fermer() })
	untrustedCtx, cancelUntrusted := context.WithTimeout(context.Background(), time.Second)
	defer cancelUntrusted()
	if _, err := untrustedClient.Login(untrustedCtx, "user@example.test", "password"); err == nil {
		t.Fatal("expected an error for an untrusted server certificate")
	}

	if _, err := Connect(listener.Addr().String(), caPath, clientCertPath, filepath.Join(dir, "missing.key")); err == nil {
		t.Fatal("expected an error for a missing client key")
	}
	invalidCA := filepath.Join(dir, "invalid-ca.crt")
	if err := os.WriteFile(invalidCA, []byte("not a certificate"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, err := Connect(listener.Addr().String(), invalidCA, clientCertPath, clientKeyPath); err == nil {
		t.Fatal("expected an error for an invalid CA")
	}
}
