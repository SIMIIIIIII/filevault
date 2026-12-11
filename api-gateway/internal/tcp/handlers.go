package tcp

import (
	"encoding/binary"
	"fmt"
	"io"

	"github.com/SIMIIIII/api-gateway/filevault"
)

func writeAll(w io.Writer, data []byte) error {
	for len(data) > 0 {
		n, err := w.Write(data)
		if err != nil {
			return err
		}
		if n == 0 {
			return io.ErrShortWrite
		}
		data = data[n:]
	}
	return nil
}

func send(buffer io.Writer, payload []byte, request filevault.RequestListTcp) error {
	var header [4]byte
	binary.BigEndian.PutUint32(header[:], uint32(len(payload)))

	if err := writeAll(buffer, []byte{byte(request)}); err != nil {
		return fmt.Errorf("envoyer le type de la requête: %w", err)
	}
	if err := writeAll(buffer, header[:]); err != nil {
		return fmt.Errorf("envoyer la taille: %w", err)
	}
	if err := writeAll(buffer, payload); err != nil {
		return fmt.Errorf("envoyer la requête: %w", err)
	}
	return nil
}

func received(buffer io.Reader, maxResponseSize uint64) ([]byte, error) {
	var headerResponse [8]byte
	if _, err := io.ReadFull(buffer, headerResponse[:]); err != nil {
		return nil, fmt.Errorf("lire la taille de la réponse : %w", err)
	}

	size := binary.BigEndian.Uint64(headerResponse[:])

	if size > maxResponseSize {
		return nil, fmt.Errorf("réponse trop grande : %d octets", size)
	}

	payloadResponse := make([]byte, int(size))
	if _, err := io.ReadFull(buffer, payloadResponse); err != nil {
		return nil, fmt.Errorf("lire la réponse : %w", err)
	}

	return payloadResponse, nil
}
