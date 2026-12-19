// Loopback-only SMB fixture for tests with a temporary share.
package main

import (
	"log"
	"os"

	"github.com/jfjallid/go-smb/ntlmssp"
	"github.com/jfjallid/go-smb/smb"
	"github.com/jfjallid/go-smb/smb/server"
	"github.com/jfjallid/go-smb/smb/server/filevfs"
)

func main() {
	fs, err := filevfs.New(filevfs.Options{Root: os.Args[1]})
	if err != nil {
		log.Fatal(err)
	}
	auth := &server.MapAuthenticator{
		Domain: "WORKGROUP",
		Accounts: map[string]*server.Account{
			os.Getenv("TEST_USER"): {NTHash: ntlmssp.Ntowfv1(os.Getenv("TEST_PASS"))},
		},
	}
	srv := &server.Server{Config: &server.ServerConfig{SigningRequired: true, RequireEncryption: true, MaxDialect: smb.DialectSmb_3_0_2, Authenticator: auth}}
	srv.RegisterShare("public", server.Share{Type: smb.ShareTypeDisk, VFS: fs})
	log.Fatal(srv.ListenAndServe("127.0.0.1:" + os.Args[2]))
}
